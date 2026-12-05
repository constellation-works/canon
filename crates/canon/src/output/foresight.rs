//! The `foresight` payload and its human view: one row per shipped question,
//! the table the kit's sink renders in table mode and as tab-separated lines
//! otherwise.

use canon_core::format::foresight::Answer;
use canon_core::format::foresight::question::Question;
use cw_cli::{Cell, Column, Role, Table};
use serde::Serialize;

/// The `answer` of a question `foresight.toml` does not answer.
const UNANSWERED: &str = "unanswered";

/// The questions and their answers as every output mode sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ForesightPayload {
    /// The directory the canon was read from, as given.
    pub(crate) dir: String,
    /// Every shipped question, in shipped order.
    pub(crate) questions: Vec<QuestionPayload>,
    /// How many questions have an answer.
    pub(crate) answered: usize,
    /// How many have none.
    pub(crate) unanswered: usize,
}

impl ForesightPayload {
    /// The payload for the canon in `dir`.
    pub(crate) fn new(dir: String, questions: Vec<(Question, Option<Answer>)>) -> Self {
        let questions: Vec<QuestionPayload> = questions
            .into_iter()
            .map(|(question, answer)| QuestionPayload::new(question, answer))
            .collect();
        let unanswered: usize = questions
            .iter()
            .filter(|question| question.answer == UNANSWERED)
            .count();
        let answered = questions.len() - unanswered;
        Self {
            dir,
            questions,
            answered,
            unanswered,
        }
    }
}

/// One question and its answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct QuestionPayload {
    /// `Q-<topic>-<n>`.
    pub(crate) id: String,
    /// The topic it belongs to.
    pub(crate) topic: String,
    /// The question.
    pub(crate) text: String,
    /// `rule`, `not_applicable`, `accepted` or `unanswered`.
    pub(crate) answer: &'static str,
    /// The rules a `rule` answer names, each `STD-nn §Rn`; else empty.
    pub(crate) rules: Vec<String>,
    /// The reason a `not_applicable` or `accepted` answer gives; else
    /// `null`.
    pub(crate) reason: Option<String>,
}

impl QuestionPayload {
    /// The payload for `question` answered by `answer`.
    fn new(question: Question, answer: Option<Answer>) -> Self {
        let (kind, rules, reason) = match answer {
            None => (UNANSWERED, Vec::new(), None),
            Some(Answer::Rule(citations)) => {
                let rules = citations
                    .iter()
                    .map(|citation| format!("{} §R{}", citation.id, citation.rule))
                    .collect();
                ("rule", rules, None)
            }
            Some(Answer::NotApplicable(reason)) => ("not_applicable", Vec::new(), Some(reason)),
            Some(Answer::Accepted(reason)) => ("accepted", Vec::new(), Some(reason)),
        };
        Self {
            id: question.id,
            topic: question.topic,
            text: question.text,
            answer: kind,
            rules,
            reason,
        }
    }
}

/// One row per question, `ID  ANSWER  DETAIL  QUESTION`: the detail is the
/// rules or the reason.
pub(super) fn to_table(foresight: &ForesightPayload) -> Table {
    let mut table = Table::new([
        Column::new("ID"),
        Column::new("ANSWER"),
        Column::new("DETAIL").truncatable(),
        Column::new("QUESTION").truncatable(),
    ]);
    for question in &foresight.questions {
        let detail = question
            .reason
            .clone()
            .unwrap_or_else(|| question.rules.join(", "));
        let answer = Cell::new(question.answer);
        let answer = if question.answer == UNANSWERED {
            answer.role(Role::Warn)
        } else {
            answer
        };
        table.push([
            Cell::new(question.id.clone()),
            answer,
            Cell::new(detail),
            Cell::new(question.text.clone()),
        ]);
    }
    table
}
