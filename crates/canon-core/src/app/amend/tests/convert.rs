//! What a conversion reads from a standard's *Applies to*.

use crate::app::amend::convert::plan;
use crate::app::amend::text;
use crate::format::vocabulary;

/// A vocabulary with the profiles `rust` (alias `rs`) and `cli`.
const VOCABULARY: &str = "\
[profile.rust]
title = \"Rust source\"
kind = \"language\"
detect = [\"**/*.rs\"]
means = \"The repository holds Rust source\"
aliases = [\"rs\"]

[profile.cli]
title = \"Command line\"
kind = \"surface\"
detect = []
means = \"The repository ships a command\"
";

/// The rules of the standard every test plans.
const RULES: &str = "\
# Title

## Rules

### Core

- **R1.** One MUST hold.
- **R2.** Two MUST hold.

### Rust profile

- **R3.** Three MUST hold.
- **R4.** Four MUST hold.
";

/// The plan for the standard with `applies` as its *Applies to*: the
/// profiles it applies to, and each subgroup with its rules.
fn planned(applies: &str) -> (Vec<String>, Vec<(String, Vec<u32>)>) {
    let (vocabulary, problems) = vocabulary::parse(VOCABULARY);
    assert!(problems.is_empty(), "{problems:?}");
    let standard = format!("{RULES}\n## Applies to\n\n{applies}\n\n## Deviations\n\nNone.\n");
    let found = plan(&text::lines(&standard), &vocabulary);
    (
        found.applies,
        found
            .subgroups
            .into_iter()
            .map(|(key, rules)| (key, rules.into_iter().collect()))
            .collect(),
    )
}

#[test]
fn no_profile_wording_plans_nothing() {
    assert_eq!(planned("`universal`."), (Vec::new(), Vec::new()));
    assert_eq!(
        planned("Every repository of the canon, whatever it holds."),
        (Vec::new(), Vec::new())
    );
}

#[test]
fn a_profile_given_a_cluster_or_numbers_takes_those_rules() {
    let rust = (Vec::new(), vec![("rust".to_owned(), vec![3, 4])]);
    let by_cluster = planned(
        "- `universal`: every rule a profile does not name.\n\
         - `rust`: the rules in the `Rust profile` cluster.",
    );
    assert_eq!(by_cluster, rust);
    let by_alias_and_numbers = planned("- `universal`: R1, R2.\n- `rs`: R3, R4.");
    assert_eq!(by_alias_and_numbers, rust);
    let two = planned("- `universal`: the rest.\n- `cli`: R2.\n- `rust`: R4.");
    assert_eq!(
        two,
        (
            Vec::new(),
            vec![("cli".to_owned(), vec![2]), ("rust".to_owned(), vec![4])]
        )
    );
}

#[test]
fn a_profile_that_names_no_rule_or_every_rule_is_what_the_standard_applies_to() {
    assert_eq!(
        planned("- `rust`: every rule."),
        (vec!["rust".to_owned()], Vec::new())
    );
    assert_eq!(
        planned("- `cli`: R1, R2, R3, R4."),
        (vec!["cli".to_owned()], Vec::new())
    );
}
