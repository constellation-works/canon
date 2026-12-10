//! The redactor and the inbox's writers: each value and shape it masks, each
//! ordinary word it leaves, and every command that persists free text
//! storing none of a secret (STD-05 R13, R14).

#![expect(
    clippy::disallowed_methods,
    reason = "a test reads the database file's bytes; production code may not"
)]

use super::resolve::{CHANGE, fixture, new};
use crate::app::amend::Input;
use crate::app::inbox::redact::{Redactor, SECRET_VARS};
use crate::app::inbox::rule;
use crate::app::inbox::{self, Command, Filter, NewItem, Outcome, Resolution};
use crate::{Env, Origin, Runtime, State};
use canon_store::Store;
use canon_store::contract::{Draft, Item, ItemId, Kind, Line, Text};
use cw_testkit::TempRoot;
use time::OffsetDateTime;

/// A live value of a secret variable.
const VALUE: &str = "hunter2-hunter2-live";

/// A provider key shape: a GitHub personal access token.
const GITHUB_KEY: &str = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";

/// The writers `inbox` has, each tested here or in `import.rs`.
const WRITERS: [&str; 5] = ["file", "draft", "resolve", "import", "write"];

fn redactor() -> Redactor {
    Redactor::from_env(&Env::from_vars([
        ("GITHUB_TOKEN", VALUE),
        ("HOME", "/home/someone"),
    ]))
}

#[test]
fn a_live_secret_value_is_masked_wherever_it_stands_as_a_word() {
    let masked = redactor().text(&format!("token {VALUE}, then {VALUE}."));
    assert_eq!(masked, "token ***, then ***.");
}

#[test]
fn a_value_inside_a_longer_identifier_is_not_masked() {
    let text = format!("see my_{VALUE}_name and {VALUE}x");
    assert_eq!(redactor().text(&text), text);
}

#[test]
fn a_short_value_and_an_unlisted_variable_mask_nothing() {
    let env = Env::from_vars([("GITHUB_TOKEN", "true"), ("EDITOR", "hunter2-hunter2-live")]);
    let redactor = Redactor::from_env(&env);
    let text = "it is true that hunter2-hunter2-live is a word here";
    assert_eq!(redactor.text(text), text);
}

#[test]
fn an_ordinary_word_in_a_secret_variable_is_not_masked() {
    let env = Env::from_vars([("GITHUB_TOKEN", "credential")]);
    let redactor = Redactor::from_env(&env);
    let text = "the credential is stored here";
    assert_eq!(redactor.text(text), text);
}

#[test]
fn a_bearer_token_and_a_provider_key_are_masked() {
    let masked = redactor().text(&format!(
        "curl -H 'Authorization: Bearer abc123.def456-ghi' and {GITHUB_KEY}; \
         AKIAABCDEFGHIJKLMNOP; Authorization: Bearer alphabetic-token"
    ));
    assert_eq!(
        masked,
        "curl -H 'Authorization: Bearer ***' and ***; ***; Authorization: Bearer ***"
    );
}

#[test]
fn ordinary_words_and_identifiers_are_left_alone() {
    let text = "Bearer authentication, task-ghp_0123456789abcdefghijklmnopqrstuvwxyzAB, \
                sk-learn-pipeline, AKIA short, a bearer";
    assert_eq!(redactor().text(text), text);
}

#[test]
fn a_draft_masks_each_string_at_any_depth() {
    let draft = canon_store::contract::Draft::try_from(serde_json::json!({
        "text": VALUE, "nested": [{"why": format!("key {GITHUB_KEY}")}], "count": 2,
    }))
    .unwrap();
    let mut item = rule::item(
        new(Kind::Gap),
        "house",
        ItemId::FIRST,
        OffsetDateTime::UNIX_EPOCH,
    )
    .unwrap();
    item.draft = Some(draft);
    let item = redactor().item(item).unwrap();
    let json = serde_json::to_string(item.draft.as_ref().unwrap()).unwrap();
    assert!(
        !json.contains(VALUE) && !json.contains(GITHUB_KEY),
        "{json}"
    );
    assert!(json.contains("\"count\":2"), "{json}");
}

#[test]
fn every_secret_variable_is_one_the_redactor_reads() {
    let vars = SECRET_VARS.map(|name| (name, "long-enough-value"));
    let masked = Redactor::from_env(&Env::from_vars(vars)).text("long-enough-value");
    assert_eq!(masked, "***");
}

/// A runtime whose environment holds [`VALUE`], so a command masks it.
fn secret_runtime() -> (TempRoot, Runtime, Origin) {
    let (temp, _plain, origin) = fixture();
    let data = temp.path().join("data");
    let env = Env::from_vars([("GITHUB_TOKEN", VALUE)]);
    let runtime = Runtime::new(&data, State::new(Store::open(&data)).with_env(env));
    (temp, runtime, origin)
}

/// Free text that carries a live value and a key shape.
fn leaky() -> String {
    format!("see {VALUE} and {GITHUB_KEY}")
}

/// What each command that persists free text is: exhaustive, so a command
/// added to the inbox must say whether it writes, and this inventory then
/// names its test (STD-05 R13).
fn writer(command: &Command) -> Option<&'static str> {
    match command {
        Command::File(_) => Some("file"),
        Command::Draft { .. } => Some("draft"),
        Command::Resolve { .. } => Some("resolve"),
        Command::Import { .. } => Some("import"),
        Command::Write { .. } => Some("write"),
        Command::List(_) | Command::Show(_) => None,
    }
}

fn leaking_item() -> NewItem {
    let mut item = new(Kind::Correction);
    item.text = leaky();
    item.quote = Some(leaky());
    item.source = Some(leaky());
    item.repo = Some(leaky());
    item.at = Some(leaky());
    item
}

fn stored(runtime: &Runtime, origin: &Origin) -> Vec<Item> {
    let filter = Filter {
        canon: None,
        dir: std::path::PathBuf::from("."),
        kind: None,
        state: None,
        all: true,
    };
    match inbox::exec(runtime, origin, Command::List(filter))
        .into_parts()
        .0
    {
        Ok(Outcome::Listed(listed)) => listed.items,
        other => panic!("{other:?}"),
    }
}

/// The store's database file holds neither the value nor the key.
fn assert_database_clean(temp: &TempRoot) {
    let path = temp.path().join("data");
    let mut files = 0;
    for entry in std::fs::read_dir(&path).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap_or_default();
        files += 1;
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(VALUE) && !text.contains(GITHUB_KEY));
    }
    assert!(files > 0);
}

#[test]
fn the_writers_inventory_names_each_command_that_persists_text() {
    let commands = [
        Command::File(new(Kind::Gap)),
        Command::Draft {
            id: ItemId::FIRST,
            input: Input::Json(CHANGE.as_bytes().to_vec()),
        },
        Command::Resolve {
            id: ItemId::FIRST,
            resolution: Resolution::Rejected(String::from("no")),
        },
        Command::Import {
            from: inbox::Scribe::Relay {
                root: std::path::PathBuf::from("."),
            },
            canon: None,
            dir: std::path::PathBuf::from("."),
        },
        Command::List(Filter {
            canon: None,
            dir: std::path::PathBuf::from("."),
            kind: None,
            state: None,
            all: true,
        }),
        Command::Show(ItemId::FIRST),
        Command::Write {
            id: ItemId::FIRST,
            dir: std::path::PathBuf::from("."),
        },
    ];
    let named: Vec<_> = commands.iter().filter_map(writer).collect();
    assert_eq!(named, WRITERS);
}

#[test]
fn filing_stores_no_secret_in_any_field() {
    let (temp, runtime, origin) = secret_runtime();
    let filed = inbox::exec(&runtime, &origin, Command::File(leaking_item()))
        .into_parts()
        .0;
    assert!(matches!(filed, Ok(Outcome::Changed { .. })), "{filed:?}");
    let items = stored(&runtime, &origin);
    let item = &items[0];
    let said = item.said.as_ref().unwrap();
    let fields = [
        item.text.as_str(),
        said.quote.as_str(),
        said.source.as_str(),
        item.repo.as_ref().unwrap().as_str(),
        item.at.as_ref().unwrap().as_str(),
    ];
    for field in fields {
        assert_eq!(field, "see *** and ***");
    }
    assert_database_clean(&temp);
}

#[test]
fn drafting_stores_no_secret_in_the_change() {
    let (temp, runtime, origin) = secret_runtime();
    let id = super::resolve::file(&runtime, &origin, Kind::Gap);
    let change = CHANGE.replace("Narrower.", &leaky());
    let drafted = inbox::exec(
        &runtime,
        &origin,
        Command::Draft {
            id,
            input: Input::Json(change.into_bytes()),
        },
    )
    .into_parts()
    .0;
    assert!(
        matches!(drafted, Ok(Outcome::Changed { .. })),
        "{drafted:?}"
    );
    let items = stored(&runtime, &origin);
    let draft = serde_json::to_string(items[0].draft.as_ref().unwrap()).unwrap();
    assert!(draft.contains("see *** and ***"), "{draft}");
    assert_database_clean(&temp);
}

/// A correction, as its owner files it, whose quote holds [`VALUE`]: filing
/// masks the quote, so the stored item holds `see ***`.
fn redacted_correction() -> NewItem {
    let mut item = new(Kind::Correction);
    item.quote = Some(format!("see {VALUE}"));
    item
}

/// A change whose `why` repeats the quote with the secret unmasked.
fn change_quoting_the_secret() -> serde_json::Value {
    let mut change: serde_json::Value = serde_json::from_str(CHANGE).unwrap();
    change["why"] = serde_json::Value::String(format!("Asked to see {VALUE}."));
    change
}

#[test]
fn drafting_refuses_the_unredacted_quote_of_a_redacted_correction() {
    let (_temp, runtime, origin) = secret_runtime();
    let filed = inbox::exec(&runtime, &origin, Command::File(redacted_correction()))
        .into_parts()
        .0;
    assert!(matches!(filed, Ok(Outcome::Changed { .. })), "{filed:?}");
    assert_eq!(
        stored(&runtime, &origin)[0]
            .said
            .as_ref()
            .unwrap()
            .quote
            .as_str(),
        "see ***"
    );

    let drafted = inbox::exec(
        &runtime,
        &origin,
        Command::Draft {
            id: ItemId::FIRST,
            input: Input::Json(change_quoting_the_secret().to_string().into_bytes()),
        },
    )
    .into_parts()
    .0;

    assert_eq!(drafted.unwrap_err().code(), "item_quote_in_draft");
    let items = stored(&runtime, &origin);
    assert!(items[0].draft.is_none());
}

#[test]
fn writing_refuses_a_stored_draft_whose_redaction_holds_the_quote() {
    let (temp, runtime, origin) = secret_runtime();
    let item = rule::item(
        {
            let mut item = redacted_correction();
            item.quote = Some(String::from("see ***"));
            item
        },
        "house",
        ItemId::FIRST,
        OffsetDateTime::UNIX_EPOCH,
    )
    .unwrap();
    let draft = Draft::try_from(change_quoting_the_secret()).unwrap();
    let item = rule::drafted(item, draft, OffsetDateTime::UNIX_EPOCH).unwrap();
    Store::open(temp.path().join("data"))
        .write(|tx| {
            tx.inbox().put(&item)?;
            Ok(())
        })
        .unwrap();

    let written = inbox::exec(
        &runtime,
        &origin,
        Command::Write {
            id: ItemId::FIRST,
            dir: temp.path().join("canon"),
        },
    )
    .into_parts()
    .0;

    assert_eq!(written.unwrap_err().code(), "item_quote_in_draft");
}

#[test]
fn resolving_stores_no_secret_in_the_reason() {
    let (temp, runtime, origin) = secret_runtime();
    let id = super::resolve::file(&runtime, &origin, Kind::Gap);
    let resolved = inbox::exec(
        &runtime,
        &origin,
        Command::Resolve {
            id,
            resolution: Resolution::Rejected(leaky()),
        },
    )
    .into_parts()
    .0;
    assert!(
        matches!(resolved, Ok(Outcome::Changed { .. })),
        "{resolved:?}"
    );
    let items = stored(&runtime, &origin);
    assert_eq!(items[0].state.outcome().as_deref(), Some("see *** and ***"));
    assert_database_clean(&temp);
}

#[test]
fn writing_a_legacy_draft_redacts_it_before_amend_persists() {
    let (temp, runtime, origin) = secret_runtime();
    let data = temp.path().join("data");
    let store = Store::open(&data);
    let mut change: serde_json::Value = serde_json::from_str(CHANGE).unwrap();
    change["text"] = serde_json::Value::String(leaky());
    let draft = Draft::try_from(change).unwrap();
    let item = rule::item(
        new(Kind::Gap),
        "example",
        ItemId::FIRST,
        time::OffsetDateTime::UNIX_EPOCH,
    )
    .unwrap();
    let item = rule::drafted(item, draft, time::OffsetDateTime::UNIX_EPOCH).unwrap();
    store
        .write(|tx| {
            tx.inbox().put(&item)?;
            Ok(())
        })
        .unwrap();

    let dir = temp.path().join("canon");
    copy_fixture(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon")),
        &dir,
    );
    for args in [
        &(["init", "-q"][..]),
        &(["add", "-A"][..]),
        &([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ][..]),
    ] {
        assert!(
            temp.command("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }

    let written = inbox::exec(
        &runtime,
        &origin,
        Command::Write {
            id: ItemId::FIRST,
            dir: dir.clone(),
        },
    )
    .into_parts()
    .0;
    assert!(
        matches!(written, Ok(Outcome::Written { .. })),
        "{written:?}"
    );
    let standard =
        std::fs::read_to_string(dir.join("standards/STD-02-todo-comments/STD-02.md")).unwrap();
    assert!(standard.contains("***"), "{standard}");
    assert!(!standard.contains(VALUE) && !standard.contains(GITHUB_KEY));
}

/// `max` characters: `Authorization: Bearer <token>`, then filler set off from
/// the token by a space, so the filler is not part of the token.
fn bearer_header(max: usize, token: &str) -> String {
    let head = format!("Authorization: Bearer {token} ");
    format!("{head}{}", "x".repeat(max - head.len()))
}

/// A store holding one open gap whose text is `Text::MAX_CHARS` characters
/// with a one- or two-character bearer token in its header.
fn stored_at_the_text_limit(token: &str) -> (TempRoot, Runtime, Origin) {
    let (temp, runtime, origin) = fixture();
    let mut gap = new(Kind::Gap);
    gap.text = bearer_header(Text::MAX_CHARS, token);
    let item = rule::item(gap, "example", ItemId::FIRST, OffsetDateTime::UNIX_EPOCH).unwrap();
    Store::open(temp.path().join("data"))
        .write(|tx| {
            tx.inbox().put(&item)?;
            Ok(())
        })
        .unwrap();
    (temp, runtime, origin)
}

#[test]
fn a_short_bearer_token_at_the_field_limits_is_masked_without_growing() {
    for token in ["a", "ab"] {
        let stars = "*".repeat(token.len());
        let text_masked = bearer_header(Text::MAX_CHARS, &stars);
        let line_masked = bearer_header(Line::MAX_CHARS, &stars);
        let mut correction = new(Kind::Correction);
        correction.text = bearer_header(Text::MAX_CHARS, token);
        correction.quote = Some(bearer_header(Text::MAX_CHARS, token));
        correction.source = Some(bearer_header(Line::MAX_CHARS, token));
        correction.repo = Some(bearer_header(Line::MAX_CHARS, token));
        correction.at = Some(bearer_header(Line::MAX_CHARS, token));
        let canon = bearer_header(Line::MAX_CHARS, token);
        let item = rule::item(
            correction,
            &canon,
            ItemId::FIRST,
            OffsetDateTime::UNIX_EPOCH,
        )
        .unwrap();

        let redacted = redactor().item(item).unwrap();

        let said = redacted.said.as_ref().unwrap();
        assert_eq!(redacted.text.as_str(), text_masked);
        assert_eq!(said.quote.as_str(), text_masked);
        assert_eq!(said.source.as_str(), line_masked);
        assert_eq!(redacted.repo.as_ref().unwrap().as_str(), line_masked);
        assert_eq!(redacted.at.as_ref().unwrap().as_str(), line_masked);
        assert_eq!(redacted.canon.as_str(), line_masked);
    }
}

#[test]
fn drafting_an_item_at_the_text_limit_with_a_short_bearer_token_succeeds() {
    for token in ["a", "ab"] {
        let (_temp, runtime, origin) = stored_at_the_text_limit(token);
        let drafted = inbox::exec(
            &runtime,
            &origin,
            Command::Draft {
                id: ItemId::FIRST,
                input: Input::Json(CHANGE.as_bytes().to_vec()),
            },
        )
        .into_parts()
        .0;
        assert!(
            matches!(drafted, Ok(Outcome::Changed { .. })),
            "{drafted:?}"
        );
        let items = stored(&runtime, &origin);
        let masked = bearer_header(Text::MAX_CHARS, &"*".repeat(token.len()));
        assert_eq!(items[0].text.as_str(), masked);
    }
}

#[test]
fn resolving_an_item_at_the_text_limit_with_a_short_bearer_token_succeeds() {
    for token in ["a", "ab"] {
        let (_temp, runtime, origin) = stored_at_the_text_limit(token);
        let resolved = inbox::exec(
            &runtime,
            &origin,
            Command::Resolve {
                id: ItemId::FIRST,
                resolution: Resolution::Rejected(String::from("no")),
            },
        )
        .into_parts()
        .0;
        assert!(
            matches!(resolved, Ok(Outcome::Changed { .. })),
            "{resolved:?}"
        );
        let items = stored(&runtime, &origin);
        let masked = bearer_header(Text::MAX_CHARS, &"*".repeat(token.len()));
        assert_eq!(items[0].text.as_str(), masked);
    }
}

fn copy_fixture(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let source = entry.unwrap().path();
        let target = to.join(source.file_name().unwrap());
        if source.is_dir() {
            copy_fixture(&source, &target);
        } else {
            std::fs::copy(source, target).unwrap();
        }
    }
}
