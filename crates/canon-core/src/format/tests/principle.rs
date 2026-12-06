//! The canon principles: their bullets, the retired ones and what a
//! `CP-n` citation resolves to.

use crate::format::principle::{Resolved, changelog_has, parse, parse_id};

/// Principles at version 3: CP-1 and CP-4 live, CP-2 replaced by CP-3,
/// itself replaced by CP-4.
const PRINCIPLES: &str = "---\ntitle: Canon principles\nversion: 3\nstatus: active\n---\n\n## \
    Principles\n\n- **CP-4. Last.** Four.\n- **CP-1. First.** One.\n\n## Retired\n\n- **CP-2. \
    Two.** *Retired in v2.* Replaced by CP-3.\n- **CP-3. Three.** *Retired in v3.* Replaced by \
    CP-4.\n";

#[test]
fn the_live_principles_keep_their_rank_and_the_retired_their_successors() {
    let (principles, problems) = parse(PRINCIPLES);

    assert!(problems.is_empty(), "{problems:?}");
    let live: Vec<(u32, &str)> = principles
        .live
        .iter()
        .map(|principle| (principle.number, principle.title.as_str()))
        .collect();
    assert_eq!(live, [(4, "Last"), (1, "First")]);
    assert_eq!(principles.version, Some(3));
    assert!(principles.defines(2));
    assert!(!principles.is_live(2));
    assert!(!principles.defines(5));
}

#[test]
fn a_citation_resolves_through_every_successor_and_no_further_than_the_version() {
    let (principles, _) = parse(PRINCIPLES);

    assert_eq!(
        principles.resolve("1", Some("3")),
        Resolved::Live {
            number: 1,
            title: "First".to_owned(),
        }
    );
    assert_eq!(
        principles.resolve("2", None),
        Resolved::Retired {
            number: 2,
            into: vec![4],
        }
    );
    assert_eq!(principles.resolve("1", Some("4")), Resolved::Unknown);
    assert_eq!(principles.resolve("99", None), Resolved::Unknown);
    assert_eq!(principles.resolve("x", None), Resolved::Unknown);
}

#[test]
fn each_problem_of_the_principles_is_one_line() {
    let text = "---\ntitle: P\nversion: 0\nstatus: live\n---\n\n## Principles\n\n- **CP-1. One.** \
        One.\n- **CP-1. Again.** Again.\n- **CP-x. Bad.**\n\n## Retired\n\n- **CP-2. Two.** \
        Gone.\n";

    let (_, problems) = parse(text);

    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("version is not a positive integer")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("status \"live\"")),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(|problem| problem.contains("CP-1")),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(|problem| problem.contains("CP-x")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("CP-2: its retired bullet has no *Retired in vN.*")),
        "{problems:?}"
    );
}

#[test]
fn a_principle_id_and_a_changelog_version_are_read() {
    assert_eq!(parse_id("CP-4"), Some(4));
    assert_eq!(parse_id("CP-0"), None);
    assert_eq!(parse_id("STD-04"), None);
    assert!(changelog_has(
        2,
        "# Changelog\n\n- v2 (2026-03-02): CP-3 retired.\n"
    ));
    assert!(!changelog_has(
        3,
        "# Changelog\n\n- v2 (2026-03-02): CP-3 retired.\n"
    ));
}
