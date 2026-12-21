//! `canon inbox import --from scribe` against a fake scribe: each new entry
//! filed once as a correction, its pickup noted, and a re-run filing
//! nothing twice; an entry the owner can still cancel deferred; and the
//! quote an item carries being the words its text restates (design §12.2).
//! STD-04 R23: exercises internal pickup deadline and relay undo fault injection hooks.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test writes a fake scribe and its answers; production code may not"
)]

use canon_store::Store;
use cw_testkit::TempRoot;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::app::amend::Input;
use crate::app::inbox::import::{cli_pickup, relay_unnoted};
use crate::app::inbox::relay::Relay;
use crate::app::inbox::{self, Command, Imported, Outcome, Scribe, Unnoted};
use crate::redact::Redactor;
use crate::script::{Call, DiagnosticSource, Diagnostics};
use crate::{Env, Origin, Runtime, State, Surface};

/// A scribe that logs each call and answers `entry list` from `list.json`
/// in its root; `entry pickup` fails while `fail-pickup` exists, stalls
/// while `sleep-pickup` does, or self-signals after noting a pickup when
/// `signal-pickup` exists.
const FAKE_SCRIBE: &str = r#"#!/bin/sh
root="$SCRIBE_ROOT"
case "$1" in --root=*) root="${1#--root=}"; shift ;; esac
printf '%s\n' "$*" >> "$root/calls"
case "$1 $2" in
  "entry list") cat "$root/list.json" ;;
  "entry pickup")
    if [ -e "$root/sleep-pickup" ]; then sleep 5; fi
    if [ -e "$root/signal-pickup" ]; then
      echo "noted" > "$root/pickup-side-effect"
      kill -TERM "$$"
    fi
    if [ -e "$root/fail-pickup" ]; then echo "spool locked" >&2; exit 1; fi
    if [ -e "$root/unreadable-pickup" ]; then
      echo "noted" > "$root/pickup-side-effect"
      echo "not JSON"
      exit 0
    fi
    echo '{"entry": "ok"}' ;;
  *) echo "unknown call" >&2; exit 2 ;;
esac
"#;

struct Fake {
    temp: TempRoot,
    runtime: Runtime,
    scribe: Scribe,
}

impl Fake {
    fn new() -> Self {
        let temp = TempRoot::new("CANON").unwrap();
        let root = temp.path().join("scribe");
        std::fs::create_dir(&root).unwrap();
        let canon = temp.path().join("canon");
        std::fs::create_dir(&canon).unwrap();
        std::fs::write(
            canon.join("canon.toml"),
            "[canon]\nformat = 1\nname = \"house\"\n",
        )
        .unwrap();
        let program = temp.path().join("scribe-fake");
        std::fs::write(&program, FAKE_SCRIBE).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let data = temp.path().join("data");
        let env = Env::from_vars([
            ("PATH", "/usr/bin:/bin"),
            ("SCRIBE_ROOT", root.to_str().unwrap()),
            ("CANON_SECRET", "never passed"),
        ]);
        let runtime = Runtime::new(&data, State::new(Store::open(&data)).with_env(env));
        let scribe = Scribe::Cli {
            program: program.display().to_string(),
            root: None,
        };
        Self {
            temp,
            runtime,
            scribe,
        }
    }

    fn root(&self) -> PathBuf {
        self.temp.path().join("scribe")
    }

    fn canon(&self) -> PathBuf {
        self.temp.path().join("canon")
    }

    fn format_two(&self) {
        std::fs::write(
            self.canon().join("canon.toml"),
            "[canon]\nformat = 2\nname = \"house\"\n\n[canon.charter]\nstandard_min = 1\n",
        )
        .unwrap();
    }

    fn list(&self, entries: &[serde_json::Value]) {
        let listing =
            serde_json::json!({"entries": entries, "total": entries.len(), "truncated": false});
        std::fs::write(self.root().join("list.json"), listing.to_string()).unwrap();
    }

    fn import(&self) -> Result<Imported, &'static str> {
        let command = Command::Import {
            from: self.scribe.clone(),
            canon: None,
            dir: self.canon(),
        };
        let origin = Origin::new(Surface::CLI, None);
        match inbox::exec(&self.runtime, &origin, command).into_parts().0 {
            Ok(Outcome::Imported(imported)) => Ok(imported),
            Ok(other) => panic!("{other:?}"),
            Err(err) => Err(err.code()),
        }
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.root().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn entry(id: &str, author: &str, picked_up: bool) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "tag": "standard",
        "status": "active",
        "project": "canon",
        "content": format!("rule from {id}"),
        "said": (author == "user").then(|| format!("#scribe standard: words of {id}")),
        "quote": (author == "agent" && id != "standard-3")
            .then(|| format!("checked words of {id}")),
        "cite": {"session": "s-9", "line": 4},
        "author": {"kind": author, "name": "someone"},
        "action": {"picked_up": picked_up, "pickups": [], "past_cancel_window": true},
        "window": null
    })
}

fn entries(picked: bool) -> Vec<serde_json::Value> {
    vec![
        entry("standard-1", "user", picked),
        entry("standard-2", "agent", picked),
        entry("standard-3", "agent", false),
        entry("standard-4", "user", true),
    ]
}

fn exists(path: &Path) -> bool {
    path.exists()
}

#[test]
fn each_new_entry_is_filed_once_and_its_pickup_noted() {
    let fake = Fake::new();
    fake.list(&entries(false));
    std::fs::write(fake.root().join("fail-pickup"), "").unwrap();

    // The first run files two entries and cannot note either pickup.
    let first = fake.import().unwrap();
    let filed: Vec<_> = first
        .filed
        .iter()
        .map(|filed| filed.entry.as_str())
        .collect();
    assert_eq!(filed, ["standard-1", "standard-2"]);
    assert!(first.filed.iter().all(|filed| match &filed.unnoted {
        Some(Unnoted::NotNoted(why)) => why.contains("spool locked"),
        Some(Unnoted::OutcomeUnknown(_)) | None => false,
    }));
    assert_eq!(
        first.skipped.len(),
        1,
        "an agent entry with no quote files nothing"
    );
    assert_eq!(first.skipped[0].entry, "standard-3");
    let user = &first.filed[0].item;
    let said = user.said.as_ref().unwrap();
    assert_eq!(
        (
            said.quote.as_str(),
            said.source.as_str(),
            user.rule.to_string().as_str()
        ),
        ("rule from standard-1", "scribe:standard-1", "new")
    );
    assert_eq!(
        (
            user.repo.as_ref().unwrap().as_str(),
            user.at.as_ref().unwrap().as_str()
        ),
        ("canon", "session:s-9")
    );
    assert_eq!(
        first.filed[1].item.said.as_ref().unwrap().quote.as_str(),
        "checked words of standard-2"
    );

    // The second run files nothing again and notes both pickups.
    std::fs::remove_file(fake.root().join("fail-pickup")).unwrap();
    let second = fake.import().unwrap();
    assert!(second.filed.is_empty());
    let already: Vec<_> = second
        .already
        .iter()
        .map(|linked| {
            (
                linked.entry.as_str(),
                linked.id.clone(),
                linked.unnoted.is_none(),
            )
        })
        .collect();
    assert_eq!(
        already,
        [
            ("standard-1", first.filed[0].item.id.clone(), true),
            ("standard-2", first.filed[1].item.id.clone(), true),
        ]
    );
    let pickups: Vec<_> = fake
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("entry pickup"))
        .collect();
    assert_eq!(
        pickups.last().unwrap(),
        "entry pickup standard-2 --author canon --json"
    );

    // Once scribe shows them picked up, nothing is read as new.
    fake.list(&entries(true));
    let third = fake.import().unwrap();
    assert!(third.filed.is_empty() && third.already.is_empty());
    assert_eq!(
        fake.calls().first().unwrap(),
        "entry list --tag standard --status active --json"
    );
}

#[test]
fn a_pickup_that_runs_past_its_deadline_is_an_unknown_outcome_not_a_failure() {
    let fake = Fake::new();
    let Scribe::Cli { program, .. } = &fake.scribe else {
        panic!("not a cli scribe");
    };
    let call = Call::new(
        vec![program.clone()],
        Duration::from_secs(1),
        vec![
            (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
            (OsString::from("SCRIBE_ROOT"), fake.root().into_os_string()),
        ],
        Diagnostics::new(
            DiagnosticSource::Scribe,
            fake.runtime.state().store().clone(),
            Redactor::from_env(fake.runtime.state().env()),
        ),
    )
    .unwrap();
    std::fs::write(fake.root().join("sleep-pickup"), "").unwrap();
    let Unnoted::OutcomeUnknown(why) = cli_pickup(&call, "standard-1").unwrap_err() else {
        panic!("a deadline stop must be OutcomeUnknown");
    };
    assert!(
        why.contains("outcome unknown") && why.contains("deadline"),
        "{why}"
    );

    std::fs::remove_file(fake.root().join("sleep-pickup")).unwrap();
    std::fs::write(fake.root().join("fail-pickup"), "").unwrap();
    let Unnoted::NotNoted(why) = cli_pickup(&call, "standard-1").unwrap_err() else {
        panic!("a non-zero exit must be NotNoted");
    };
    assert!(
        why.contains("spool locked") && !why.contains("outcome unknown"),
        "an exit is a failure: {why}"
    );
}

#[test]
fn an_unreadable_pickup_reply_is_unknown_and_retry_does_not_file_again() {
    let fake = Fake::new();
    fake.list(&[entry("standard-1", "user", false)]);
    std::fs::write(fake.root().join("unreadable-pickup"), "").unwrap();

    let first = fake.import().unwrap();
    assert_eq!(first.filed.len(), 1);
    let Some(Unnoted::OutcomeUnknown(why)) = first.filed[0].unnoted.as_ref() else {
        panic!("an unreadable pickup reply must be OutcomeUnknown");
    };
    assert!(
        why.contains("outcome unknown") && why.contains("malformed JSON"),
        "{why}"
    );
    assert!(fake.root().join("pickup-side-effect").exists());

    std::fs::remove_file(fake.root().join("unreadable-pickup")).unwrap();
    let retry = fake.import().unwrap();
    assert!(retry.filed.is_empty());
    assert_eq!(retry.already.len(), 1);
    assert!(retry.already[0].unnoted.is_none());
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|call| call.starts_with("entry pickup"))
            .count(),
        2
    );
}

#[test]
fn a_signaled_pickup_after_its_side_effect_is_unknown_in_unnoted() {
    let fake = Fake::new();
    fake.list(&[entry("standard-1", "user", false)]);
    std::fs::write(fake.root().join("signal-pickup"), "").unwrap();

    let first = fake.import().unwrap();
    assert_eq!(first.filed.len(), 1);
    let Some(Unnoted::OutcomeUnknown(why)) = first.filed[0].unnoted.as_ref() else {
        panic!("a signaled pickup must be OutcomeUnknown");
    };
    assert!(
        why.contains("outcome unknown") && why.contains("exited with a signal"),
        "{why}"
    );
    assert_eq!(
        std::fs::read_to_string(fake.root().join("pickup-side-effect")).unwrap(),
        "noted\n"
    );

    std::fs::remove_file(fake.root().join("signal-pickup")).unwrap();
    let retry = fake.import().unwrap();
    assert!(retry.filed.is_empty());
    assert_eq!(retry.already.len(), 1);
    assert!(retry.already[0].unnoted.is_none());
}

#[test]
fn a_format_two_directory_names_imports_and_repeated_entries_are_deduped() {
    let fake = Fake::new();
    fake.format_two();
    fake.list(&[entry("standard-1", "user", false)]);

    let first = fake.import().unwrap();
    assert_eq!(first.canon, "house");
    assert_eq!(first.filed.len(), 1);
    assert_eq!(first.filed[0].item.canon.as_str(), "house");

    let second = fake.import().unwrap();
    assert!(second.filed.is_empty());
    assert_eq!(second.already.len(), 1);
    assert_eq!(second.already[0].id, first.filed[0].item.id);
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|call| call.starts_with("entry pickup"))
            .count(),
        2
    );
}

#[test]
fn a_scribe_that_fails_or_cuts_its_list_imports_nothing() {
    let fake = Fake::new();
    assert_eq!(
        fake.import().unwrap_err(),
        "scribe_failed",
        "no list.json: cat fails"
    );
    let listing =
        serde_json::json!({"entries": [entry("standard-1", "user", false)], "truncated": true});
    std::fs::write(fake.root().join("list.json"), listing.to_string()).unwrap();
    assert_eq!(fake.import().unwrap_err(), "scribe_failed");
    assert!(!exists(&fake.temp.path().join("data").join("store.db")));
}

/// A user entry as scribe records it: the `#scribe` line in `said`, the
/// owner's words in `content`.
fn owners(id: &str, said: &str, content: &str) -> serde_json::Value {
    let mut entry = entry(id, "user", false);
    entry["said"] = serde_json::json!(said);
    entry["content"] = serde_json::json!(content);
    entry
}

#[test]
fn an_owners_entry_quotes_its_content_and_a_draft_copying_it_is_refused() {
    let fake = Fake::new();
    let instruction = "Tests name the behaviour they check, not the function.";
    let approved = "Every PR states the gates it ran and their outcome.";
    let mut spoken = entry("standard-7", "agent", false);
    spoken["content"] = serde_json::json!("The agent's statement: never skip the gates.");
    spoken["quote"] = serde_json::json!("don't you ever skip the gates again");
    spoken["stated_by"] = serde_json::json!({"kind": "agent", "name": "claude"});
    fake.list(&[
        owners("standard-5", "#scribe standard", instruction),
        owners("standard-6", "#scribe approve c-12", approved),
        spoken,
    ]);
    let imported = fake.import().unwrap();
    let quotes: Vec<_> = imported
        .filed
        .iter()
        .map(|filed| filed.item.said.as_ref().unwrap().quote.as_str().to_owned())
        .collect();
    assert_eq!(
        quotes,
        [instruction, approved, "don't you ever skip the gates again"],
        "never the #scribe line"
    );

    let origin = Origin::new(Surface::CLI, None);
    for (filed, text) in imported.filed.iter().zip([instruction, approved]) {
        let change = serde_json::json!({
            "op": "change", "standard": "STD-02", "expect_version": 1, "rule": "R1",
            "text": text, "why": "As asked.", "changelog": "R1 restated."
        });
        let command = Command::Draft {
            id: filed.item.id.clone(),
            input: Input::Json(change.to_string().into_bytes()),
        };
        let outcome = inbox::exec(&fake.runtime, &origin, command).into_parts().0;
        assert_eq!(
            outcome.unwrap_err().code(),
            "item_quote_in_draft",
            "a draft copying the text of {}",
            filed.entry
        );
    }

    // A separate quote: the item text is the statement, so drafting it is
    // allowed, while drafting the quote itself is still refused.
    let separate = &imported.filed[2];
    let statement = "The agent's statement: never skip the gates.";
    let quote = "don't you ever skip the gates again";
    assert_eq!(separate.item.text.as_str(), statement);
    assert_eq!(separate.item.said.as_ref().unwrap().quote.as_str(), quote);
    let change = |text: &str| {
        serde_json::json!({
            "op": "change", "standard": "STD-02", "expect_version": 1, "rule": "R1",
            "text": text, "why": "As asked.", "changelog": "R1 restated."
        })
        .to_string()
        .into_bytes()
    };
    let command = Command::Draft {
        id: separate.item.id.clone(),
        input: Input::Json(change(quote)),
    };
    let outcome = inbox::exec(&fake.runtime, &origin, command).into_parts().0;
    assert_eq!(
        outcome.unwrap_err().code(),
        "item_quote_in_draft",
        "a draft copying the separate quote of {}",
        separate.entry
    );
    let command = Command::Draft {
        id: separate.item.id.clone(),
        input: Input::Json(change(statement)),
    };
    let outcome = inbox::exec(&fake.runtime, &origin, command).into_parts().0;
    let Ok(Outcome::Changed { .. }) = outcome else {
        panic!(
            "a draft copying the statement of {}: {outcome:?}",
            separate.entry
        );
    };
}

#[test]
fn a_separate_quote_inside_its_statement_refuses_the_statement_draft() {
    let fake = Fake::new();
    let mut contained = entry("standard-8", "agent", false);
    contained["content"] = serde_json::json!("We should NEVER   SKIP THE GATES, as agreed.");
    contained["quote"] = serde_json::json!("never skip the gates");
    let mut excluded = entry("standard-9", "agent", false);
    excluded["content"] = serde_json::json!("Every PR states the gates it ran.");
    excluded["quote"] = serde_json::json!("always run the gates first");
    fake.list(&[contained, excluded]);
    let imported = fake.import().unwrap();
    assert_eq!(imported.filed.len(), 2);
    let change = |text: &str| {
        serde_json::json!({
            "op": "change", "standard": "STD-02", "expect_version": 1, "rule": "R1",
            "text": text, "why": "As asked.", "changelog": "R1 restated."
        })
        .to_string()
        .into_bytes()
    };
    let origin = Origin::new(Surface::CLI, None);

    // The statement holds the separate quote once case and whitespace are
    // folded, so drafting either the statement or the quote is refused.
    let contained = &imported.filed[0];
    let statement = "We should NEVER   SKIP THE GATES, as agreed.";
    let quote = "never skip the gates";
    assert_eq!(contained.item.text.as_str(), statement);
    assert_eq!(contained.item.said.as_ref().unwrap().quote.as_str(), quote);
    for text in [statement, quote] {
        let command = Command::Draft {
            id: contained.item.id.clone(),
            input: Input::Json(change(text)),
        };
        let outcome = inbox::exec(&fake.runtime, &origin, command).into_parts().0;
        assert_eq!(
            outcome.unwrap_err().code(),
            "item_quote_in_draft",
            "a draft copying {text:?} of {}",
            contained.entry
        );
    }

    // A statement that excludes its separate quote drafts successfully.
    let excluded = &imported.filed[1];
    let command = Command::Draft {
        id: excluded.item.id.clone(),
        input: Input::Json(change(excluded.item.text.as_str())),
    };
    let outcome = inbox::exec(&fake.runtime, &origin, command).into_parts().0;
    let Ok(Outcome::Changed { .. }) = outcome else {
        panic!(
            "a draft copying the statement of {}: {outcome:?}",
            excluded.entry
        );
    };
}

#[test]
fn an_entry_the_owner_can_still_cancel_is_deferred_and_not_picked_up() {
    let fake = Fake::new();
    let mut open = entry("standard-8", "user", false);
    open["action"]["past_cancel_window"] = serde_json::json!(false);
    open["action"]["cancel_window_ends"] = serde_json::json!("2026-12-05T12:00:00Z");
    fake.list(std::slice::from_ref(&open));
    let first = fake.import().unwrap();
    assert!(first.filed.is_empty() && first.skipped.is_empty());
    assert_eq!(
        (
            first.deferred[0].entry.as_str(),
            first.deferred[0].until.as_deref()
        ),
        ("standard-8", Some("2026-12-05T12:00:00Z"))
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|call| call.starts_with("entry pickup")),
        "{:?}",
        fake.calls()
    );

    open["action"]["past_cancel_window"] = serde_json::json!(true);
    fake.list(&[open]);
    let second = fake.import().unwrap();
    assert_eq!((second.filed.len(), second.deferred.len()), (1, 0));
}

#[test]
fn a_bad_row_blocks_the_import_as_its_entry_could_be_filed_again() {
    let fake = Fake::new();
    fake.list(&[entry("standard-1", "user", false)]);
    assert_eq!(fake.import().unwrap().filed.len(), 1);
    canon_store::test_support::execute(
        fake.runtime.state().store(),
        "UPDATE inbox SET kind = 'nonsense';",
    )
    .unwrap();
    assert_eq!(fake.import().unwrap_err(), "inbox_import_blocked");
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|call| call.starts_with("entry pickup"))
            .count(),
        1,
        "nothing filed or noted again"
    );
}

#[test]
fn an_approved_assistant_claim_is_skipped_not_filed_as_the_owners_words() {
    let fake = Fake::new();
    let mut claim = entry("standard-9", "agent", false);
    claim["author"]["name"] = serde_json::json!("assistant");
    claim["quote"] = serde_json::json!("I will always run the gates first.");
    fake.list(&[claim]);
    let imported = fake.import().unwrap();
    assert!(imported.filed.is_empty());
    assert_eq!(imported.skipped[0].entry, "standard-9");
    assert!(
        imported.skipped[0].reason.contains("assistant"),
        "{}",
        imported.skipped[0].reason
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|call| call.starts_with("entry pickup")),
        "a skipped entry is not picked up"
    );
}

#[test]
fn an_imported_entry_is_stored_without_a_credential_it_carried() {
    let fake = Fake::new();
    let key = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";
    let mut leaking = entry("standard-1", "user", false);
    leaking["content"] = serde_json::json!(format!("use {key} here"));
    leaking["said"] = serde_json::json!(format!("#scribe standard: {key}"));
    fake.list(&[leaking]);

    let imported = fake.import().unwrap();

    let item = &imported.filed[0].item;
    let said = item.said.as_ref().unwrap();
    assert_eq!(item.text.as_str(), "use *** here");
    assert!(!said.quote.as_str().contains(key));
}

fn refuse_every_undo(_path: &Path) -> bool {
    true
}

/// A relay write that links its note and then fails, with its undo failing
/// too, may have left the note in `outbox/`, so its outcome is unknown. A
/// write whose undo succeeds leaves nothing queued, so its failure is a
/// definite refusal.
#[test]
fn a_relay_pickup_whose_undo_fails_is_unknown_and_a_clean_failure_is_not() {
    let temp = TempRoot::new("CANON").unwrap();
    let spool = temp.path().join("spool");
    std::fs::create_dir(&spool).unwrap();
    let relay = Relay::new(spool.clone());
    let now = time::OffsetDateTime::UNIX_EPOCH;

    crate::worktree::fail_next_create_after_link(Some(std::io::Error::other("fsync refused")));
    crate::worktree::fail_undo_cleanup_when(Some(refuse_every_undo));
    let stuck = relay.pickup("standard-1", now).unwrap_err();
    crate::worktree::fail_undo_cleanup_when(None);
    let Unnoted::OutcomeUnknown(why) = relay_unnoted(&stuck) else {
        panic!("a write whose undo failed must be OutcomeUnknown: {stuck}");
    };
    assert!(
        why.contains("outcome unknown") && why.contains("does not hold it"),
        "{why}"
    );

    crate::worktree::fail_next_create_after_link(Some(std::io::Error::other("fsync refused")));
    let undone = relay.pickup("standard-2", now).unwrap_err();
    let Unnoted::NotNoted(why) = relay_unnoted(&undone) else {
        panic!("a write whose undo succeeded must be NotNoted: {undone}");
    };
    assert!(
        why.contains("fsync refused") && !why.contains("outcome unknown"),
        "{why}"
    );

    let queued: Vec<String> = std::fs::read_dir(spool.join("outbox"))
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    assert!(
        queued.iter().any(|note| note.contains("standard-1")),
        "{queued:?}"
    );
    assert!(
        queued.iter().all(|note| !note.contains("standard-2")),
        "a definite refusal queues nothing: {queued:?}"
    );
}
