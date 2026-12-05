use crate::format::Tree;
use crate::format::config::{self, Canon};
use crate::format::foresight::{Answer, citing, lint, parse};
use crate::format::lint::Severity;

/// A canon with STD-05: R1 live, R2 retired and merged into R3, R3 live,
/// R4 retired and merged into nothing, R5 and R6 retired and merged into
/// each other; STD-07 retired into STD-05.
fn canon() -> (Canon, Tree) {
    let main = "\
## Rules

- **R1.** One.
- **R2.** *Retired in v2.* Two.
- **R3.** Three.
- **R4.** *Retired in v2.* Four.
- **R5.** *Retired in v2.* Five.
- **R6.** *Retired in v2.* Six.
";
    let facts = "added = \"unknown\"\norigin = \"unrecorded\"\ncheck = \"review\"\n";
    let live = format!("state = \"live\"\n{facts}");
    let retired =
        format!("state = \"retired\"\n{facts}retired = {{ version = 2, date = \"2026-12-01\" }}\n");
    let index = format!(
        "[R1]\n{live}[R2]\n{retired}merged_into = \"R3\"\n[R3]\n{live}[R4]\n{retired}\
         [R5]\n{retired}merged_into = \"R6\"\n[R6]\n{retired}merged_into = \"R5\"\n"
    );
    let tree = Tree::default()
        .with("STD-05-security/STD-05.md", main.as_bytes())
        .with("STD-05-security/rules.toml", index.as_bytes());
    let config = "[canon]\nformat = 1\nname = \"x\"\npath = \"standards\"\n\
                  retired = [{ id = \"STD-07\", into = \"STD-05\" }]\n";
    let canon = config::parse(config).unwrap().canon.unwrap();
    (canon, tree)
}

/// `(code, severity, message)` of each problem.
fn problems(text: &str) -> Vec<(&'static str, Severity, String)> {
    let (canon, tree) = canon();
    lint(text, &canon, &tree)
        .into_iter()
        .map(|problem| {
            assert_eq!(problem.standard, "foresight.toml");
            (problem.code, problem.severity, problem.message)
        })
        .collect()
}

#[test]
fn each_answer_kind_is_read() {
    let answers = parse(
        "[Q-secrets-1]\nrule = \"STD-05 §R1\"\n\
         [Q-secrets-2]\nrule = [\"STD-05 §R1\", \"STD-05 §R3\"]\n\
         [Q-spending-1]\nnot_applicable = \"Nothing is paid for.\"\n\
         [Q-people-1]\naccepted = \" The risk is taken. \"\n",
    )
    .unwrap();
    assert_eq!(answers.len(), 4);
    assert!(matches!(&answers["Q-secrets-1"], Answer::Rule(rules) if rules.len() == 1));
    assert!(matches!(&answers["Q-secrets-2"], Answer::Rule(rules) if rules[1].rule == 3));
    assert_eq!(
        answers["Q-spending-1"],
        Answer::NotApplicable("Nothing is paid for.".to_owned())
    );
    assert_eq!(
        answers["Q-people-1"],
        Answer::Accepted("The risk is taken.".to_owned())
    );
}

#[test]
fn a_malformed_file_is_refused_with_the_reason() {
    for (text, reason) in [
        ("[Q-secrets-1\n", "is not TOML"),
        ("note = \"x\"\n", "note is a value outside a table"),
        (
            "Q-secrets-1 = []\n",
            "Q-secrets-1 is a value outside a table",
        ),
        (
            "[[Q-secrets-1]]\nrule = \"STD-05 §R1\"\n",
            "[[Q-secrets-1]] is an array of tables; an answer is one [Q-secrets-1] table",
        ),
        ("[Q-secrets-1]\n", "needs exactly one of"),
        (
            "[Q-secrets-1]\nrule = \"STD-05 §R1\"\naccepted = \"x\"\n",
            "needs exactly one of",
        ),
        ("[Q-secrets-1]\nowner = \"x\"\n", "has \"owner\""),
        (
            "[Q-secrets-1]\naccepted = \"  \"\n",
            "not one non-empty line",
        ),
        (
            "[Q-secrets-1]\naccepted = \"a\\nb\"\n",
            "not one non-empty line",
        ),
        (
            "[Q-secrets-1]\naccepted = \"a\\rb\"\n",
            "not one non-empty line",
        ),
        (
            "[Q-secrets-1]\nnot_applicable = \"a\\rb\"\n",
            "not one non-empty line",
        ),
        ("[Q-secrets-1]\naccepted = 3\n", "not one non-empty line"),
        (
            "[Q-secrets-1]\nrule = \"STD-05 R1\"\n",
            "is not a rule such as",
        ),
        (
            "[Q-secrets-1]\nrule = \"STD-05@2 §R1\"\n",
            "is not a rule such as",
        ),
        ("[Q-secrets-1]\nrule = []\n", "or a list of them"),
        (
            "[Q-secrets-1]\nrule = [\"STD-05 §R1\", \"STD-05 §R1\"]\n",
            "is named twice",
        ),
    ] {
        let err = parse(text).unwrap_err();
        assert!(err.starts_with("foresight.toml: "), "{err}");
        assert!(err.contains(reason), "{text:?}: {err}");
        let found = problems(text);
        assert_eq!(found.len(), 1, "{text:?}");
        assert_eq!(found[0].0, "foresight_invalid");
        assert_eq!(found[0].1, Severity::Error);
    }
}

#[test]
fn a_rule_answer_must_name_a_live_rule_of_the_canon() {
    assert_eq!(
        problems("[Q-secrets-1]\nrule = [\"STD-05 §R1\", \"STD-05 §R3\"]\n"),
        []
    );
    let cases = [
        (
            "STD-05 §R9",
            "foresight_rule_unknown",
            "STD-05 §R9 names a rule STD-05 lacks",
        ),
        (
            "STD-06 §R1",
            "foresight_rule_unknown",
            "STD-06 §R1 names a standard the canon lacks",
        ),
        (
            "STD-05 §R2",
            "foresight_rule_retired",
            "STD-05 §R2 is retired; it was merged into STD-05 §R3",
        ),
        (
            "STD-05 §R4",
            "foresight_rule_retired",
            "STD-05 §R4 is retired",
        ),
        // A chain that loops ends at no live rule, so none is named.
        (
            "STD-05 §R5",
            "foresight_rule_retired",
            "STD-05 §R5 is retired",
        ),
        (
            "STD-07 §R1",
            "foresight_rule_retired",
            "STD-07 §R1 names a rule of STD-07, which is retired; its rules went to STD-05",
        ),
    ];
    for (rule, code, message) in cases {
        let found = problems(&format!("[Q-secrets-1]\nrule = \"{rule}\"\n"));
        assert_eq!(
            found,
            [(
                code,
                Severity::Error,
                format!("foresight.toml: [Q-secrets-1] {message}")
            )],
            "{rule}"
        );
    }
}

#[test]
fn an_answer_to_a_question_not_shipped_is_a_warning() {
    let found = problems("[Q-secrets-99]\nnot_applicable = \"x\"\n");
    assert_eq!(
        found,
        [(
            "foresight_question_unknown",
            Severity::Warning,
            "foresight.toml: [Q-secrets-99] answers no question this release ships".to_owned()
        )]
    );
}

#[test]
fn an_answer_to_a_question_not_shipped_ignores_its_rule_citations() {
    let found = problems("[Q-secrets-99]\nrule = \"STD-05 §R99\"\n");
    assert_eq!(
        found,
        [(
            "foresight_question_unknown",
            Severity::Warning,
            "foresight.toml: [Q-secrets-99] answers no question this release ships".to_owned()
        )]
    );
}

#[test]
fn an_answer_to_a_merged_question_names_the_question_that_asks_it_now() {
    let found = problems("[Q-installing-4]\nnot_applicable = \"x\"\n");
    assert_eq!(
        found,
        [(
            "foresight_question_unknown",
            Severity::Warning,
            "foresight.toml: [Q-installing-4] answers a question merged into Q-secrets-3; \
             answer Q-secrets-3 instead"
                .to_owned()
        )]
    );
}

#[test]
fn an_answer_to_a_merged_question_ignores_its_rule_citations() {
    let found = problems("[Q-installing-4]\nrule = \"STD-05 §R99\"\n");
    assert_eq!(
        found,
        [(
            "foresight_question_unknown",
            Severity::Warning,
            "foresight.toml: [Q-installing-4] answers a question merged into Q-secrets-3; \
             answer Q-secrets-3 instead"
                .to_owned()
        )]
    );
}

#[test]
fn an_active_question_still_rejects_the_same_unresolved_rule_citation() {
    assert_eq!(
        problems("[Q-secrets-1]\nrule = \"STD-05 §R99\"\n"),
        [(
            "foresight_rule_unknown",
            Severity::Error,
            "foresight.toml: [Q-secrets-1] STD-05 §R99 names a rule STD-05 lacks".to_owned()
        )]
    );
}

#[test]
fn citing_reads_the_valid_answers_beside_a_malformed_one() {
    let (canon, tree) = canon();
    let text = "[Q-secrets-1]\nrule = \"STD-05 §R2\"\n[Q-unshipped]\naccepted = false\n";
    assert!(parse(text).is_err());
    let cited = citing(text, &canon, &tree, "STD-05");
    assert_eq!(cited.len(), 1);
    assert_eq!(cited[0].code, "foresight_rule_retired");
    assert!(citing("not toml [", &canon, &tree, "STD-05").is_empty());
}
