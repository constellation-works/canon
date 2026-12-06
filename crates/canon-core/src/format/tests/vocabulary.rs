//! `vocabulary.toml`: its keys, aliases and the problems it reports.

use crate::format::vocabulary::{is_key, parse};

#[test]
fn a_vocabulary_reads_its_profile_keys_with_their_aliases_and_its_topics() {
    let text = "[profile.rust]\ntitle = \"Rust\"\nkind = \"language\"\ndetect = [\"**/*.rs\"]\n\
        aliases = [\"rs\"]\n\n[topic.errors]\ntitle = \"Errors\"\n";

    let (vocabulary, problems) = parse(text);

    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(vocabulary.profile_key("rs"), Some("rust"));
    assert_eq!(vocabulary.profile_key("rust"), Some("rust"));
    assert_eq!(vocabulary.profile_key("errors"), None);
    assert!(vocabulary.knows("errors"));
    assert!(!vocabulary.knows("go"));
}

#[test]
fn each_problem_of_a_vocabulary_is_one_line() {
    let text = "[profile.Rust]\ntitle = \" \"\nkind = \"tool\"\ndetect = [\"\"]\naliases = \
        [\"cli\"]\n\n[profile.cli]\ntitle = \"CLI\"\n\n[topic.cli]\ntitle = \"Again\"\n";

    let (_, problems) = parse(text);

    assert_eq!(
        problems,
        [
            "vocabulary.toml: key \"Rust\" is not lowercase letters, digits and hyphens",
            "vocabulary.toml: cli is in both [profile] and [topic]",
            "vocabulary.toml: [profile.Rust] has no title",
            "vocabulary.toml: [profile.Rust] kind \"tool\" is not language, surface or property",
            "vocabulary.toml: [profile.Rust] detect holds an empty glob",
            "vocabulary.toml: [profile.Rust] alias \"cli\" is not a key of its own spelling",
        ]
    );
}

#[test]
fn a_vocabulary_that_is_not_its_shape_is_one_problem() {
    let (vocabulary, problems) = parse("[profile.rust]\nname = \"Rust\"\n");

    assert!(vocabulary.profile.is_empty());
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("vocabulary.toml: "), "{problems:?}");
}

#[test]
fn a_key_is_lowercase_letters_digits_and_hyphens() {
    assert!(is_key("rust"));
    assert!(is_key("web-ui2"));
    assert!(!is_key(""));
    assert!(!is_key("-rust"));
    assert!(!is_key("Rust"));
    assert!(!is_key("rust_lang"));
}
