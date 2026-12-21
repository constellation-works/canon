//! The shipped question lists keep their contract: every id well formed and
//! unique, numbered from 1 within its topic, every topic covered, every text
//! one question that quotes no one, and a merged question pointing at one
//! still asked.
//!
//! STD-04 R23: the invariant covers compiled question tables, including questions merged away.

use std::collections::{BTreeMap, BTreeSet};

use crate::format::foresight::question::{TOPICS, every, questions};

#[test]
fn every_shipped_question_keeps_the_contract() {
    let asked: BTreeSet<String> = questions()
        .into_iter()
        .map(|question| question.id)
        .collect();
    let questions = every();
    let mut seen = BTreeSet::new();
    let mut numbers: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    let mut last_topic = 0;
    for question in &questions {
        assert!(seen.insert(question.id.as_str()), "{} twice", question.id);
        let topic = TOPICS
            .iter()
            .position(|topic| *topic == question.topic)
            .unwrap_or_else(|| panic!("{}: unknown topic", question.id));
        assert!(topic >= last_topic, "{} is out of topic order", question.id);
        last_topic = topic;
        let number = question
            .id
            .strip_prefix(&format!("Q-{}-", question.topic))
            .and_then(|digits| digits.parse::<u32>().ok())
            .unwrap_or_else(|| panic!("{} is not Q-<topic>-<n>", question.id));
        numbers.entry(&question.topic).or_default().push(number);
        let text = &question.text;
        assert!(text.ends_with('?'), "{}: not a question", question.id);
        assert!(!text.contains('\n'), "{}: more than one line", question.id);
        assert!(
            !text.contains(['"', '“', '”']),
            "{}: quotes someone",
            question.id
        );
        if let Some(target) = &question.merged_into {
            assert!(
                asked.contains(target),
                "{}: merged into {target}",
                question.id
            );
        }
    }
    for topic in TOPICS {
        let listed = numbers.get(topic).cloned().unwrap_or_default();
        let expected: Vec<u32> = (1..=u32::try_from(listed.len()).unwrap()).collect();
        assert!(!listed.is_empty(), "{topic} has no question");
        assert_eq!(listed, expected, "{topic} is not numbered from 1 in order");
    }
}
