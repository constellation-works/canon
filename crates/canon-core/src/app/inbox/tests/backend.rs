//! A command backend named in the data directory's `config.toml` receives
//! the add, list, show, draft and resolve calls the store would, as protocol 1, and
//! the store is never written (design §7). The fake answers each op from a
//! file and logs each request and its environment.
//!
//! STD-04 R23: lost, slow and signaled backend replies across every inbox operation and error.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test writes a fake backend and the data directory; production code may not"
)]

use canon_store::contract::{InboxError, ItemId, Kind, StateName};
use canon_store::{BadRecordReason, Store};
use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::resolve::{CHANGE, new};
use crate::app::amend::Input;
use crate::app::inbox::{self, Command, Filter, Outcome, Resolution};
use crate::{Env, Origin, Runtime, State, Surface};

/// Saves each request as `req.<n>` and its environment as `env.<n>`, then
/// answers with `<op>.json`, exits as `exit` says, or self-signals after an
/// add side effect when `signal` exists.
const FAKE_BACKEND: &str = r#"#!/bin/sh
dir="$FAKE_BACKEND"
n=$(ls "$dir" | grep -c '^req\.')
cat > "$dir/req.$n"
env > "$dir/env.$n"
if [ -e "$dir/sleep" ]; then sleep 5; fi
if [ -e "$dir/exit" ]; then echo "backend broke" >&2; exit 3; fi
op=$(sed -n 's/.*"op":"\([a-z]*\)".*/\1/p' "$dir/req.$n")
if [ "$op" = add ] && [ -e "$dir/signal" ]; then
  echo "persisted" > "$dir/add-side-effect"
  kill -TERM "$$"
fi
cat "$dir/$op.json"
"#;

struct Fake {
    temp: TempRoot,
    runtime: Runtime,
}

impl Fake {
    fn new(timeout: u64) -> Self {
        let temp = TempRoot::new("CANON").unwrap();
        let answers = temp.path().join("answers");
        std::fs::create_dir(&answers).unwrap();
        let program = temp.path().join("backend-fake");
        std::fs::write(&program, FAKE_BACKEND).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let data = temp.path().join("data");
        std::fs::create_dir(&data).unwrap();
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
        let config = data.join("config.toml");
        write_config(&config, &program, timeout);
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
        let env = Env::from_vars([
            ("PATH", "/usr/bin:/bin"),
            ("FAKE_BACKEND", answers.to_str().unwrap()),
            ("CANON_SECRET", "never passed"),
        ]);
        let runtime = Runtime::new(&data, State::new(Store::open(&data)).with_env(env));
        Self { temp, runtime }
    }

    fn answer(&self, op: &str, answer: &Value) {
        std::fs::write(self.dir().join(format!("{op}.json")), answer.to_string()).unwrap();
    }

    /// Gives each later call `seconds`; the backend reads `config.toml` on every call.
    fn set_timeout(&self, seconds: u64) {
        let root = self.temp.path();
        write_config(
            &root.join("data").join("config.toml"),
            &root.join("backend-fake"),
            seconds,
        );
    }

    fn dir(&self) -> PathBuf {
        self.temp.path().join("answers")
    }

    fn request(&self, number: usize) -> Value {
        let path = self.dir().join(format!("req.{number}"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn run(&self, command: Command) -> Result<Outcome, crate::Error> {
        let origin = Origin::new(Surface::CLI, None);
        inbox::exec(&self.runtime, &origin, command).into_parts().0
    }
}

/// Names `program` in `config` with `timeout` seconds for each call.
fn write_config(config: &Path, program: &Path, timeout: u64) {
    std::fs::write(
        config,
        format!(
            "[inbox]\ncommand = [{:?}]\ntimeout = {timeout}\nenv = [\"FAKE_BACKEND\"]\n",
            program.display().to_string()
        ),
    )
    .unwrap();
}

fn item(id: &str, state: &str, outcome: Option<&str>) -> Value {
    json!({
        "id": id, "canon": "house", "kind": "gap", "rule": "STD-02@1 §R1",
        "repo": null, "at": null, "text": "the rule did not say which",
        "quote": null, "source": null, "state": state, "outcome": outcome,
        "draft": if state == "open" { Value::Null } else { json!({"op": "editorial"}) },
        "filed": "2026-12-05T00:00:00Z", "updated": "2026-12-05T00:00:00Z"
    })
}

#[test]
fn the_backend_gets_every_call_and_the_store_is_never_written() {
    let fake = Fake::new(30);
    fake.answer("add", &json!({"item": item("7", "open", None)}));
    let Outcome::Changed { item: filed, path } = fake.run(Command::File(new(Kind::Gap))).unwrap()
    else {
        panic!("not a change");
    };
    assert_eq!(filed.id.to_string(), "7", "the backend assigns the id");
    assert!(path.ends_with("backend-fake"), "{}", path.display());
    let add = fake.request(0);
    assert_eq!((&add["protocol"], &add["op"]), (&json!(1), &json!("add")));
    assert!(add["item"].get("id").is_none(), "{add}");
    assert!(add["item"]["filed"].is_string(), "{add}");
    assert!(add["item"]["updated"].is_string(), "{add}");
    assert_eq!(add["item"]["text"], "the rule did not say which");

    // Only PATH, HOME and the allowed name reach it.
    let env = std::fs::read_to_string(fake.dir().join("env.0")).unwrap();
    assert!(
        env.contains("FAKE_BACKEND=") && !env.contains("CANON_SECRET"),
        "{env}"
    );

    fake.answer(
        "list",
        &json!({
            "items": [item("7", "open", None), {"id": "8", "kind": "nonsense"}],
            "bad": [{"id": "9", "reason": "unreadable"}]
        }),
    );
    let filter = Filter {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind: None,
        state: None,
        all: false,
    };
    let Outcome::Listed(listed) = fake.run(Command::List(filter)).unwrap() else {
        panic!("not a listing");
    };
    assert_eq!(listed.items.len(), 1);
    let bad: Vec<_> = listed
        .bad
        .iter()
        .map(|bad| bad.locator.to_string())
        .collect();
    assert_eq!(bad, ["item 8", "item 9"]);

    fake.answer("show", &json!({"item": item("7", "drafted", None)}));
    fake.answer(
        "resolve",
        &json!({"item": item("7", "applied", Some("STD-02@2"))}),
    );
    let id: ItemId = "7".parse().unwrap();
    let resolved = fake
        .run(Command::Resolve {
            id: id.clone(),
            resolution: Resolution::Applied(String::from("STD-02@2")),
        })
        .unwrap();
    let Outcome::Changed { item: resolved, .. } = resolved else {
        panic!("not a change");
    };
    assert_eq!(resolved.state.name(), StateName::Applied);
    let request = fake.request(3);
    assert_eq!(
        (
            &request["op"],
            &request["expect_state"],
            &request["item"]["state"]
        ),
        (&json!("resolve"), &json!("drafted"), &json!("applied"))
    );

    // canon checks the transition before it writes: a resolved item is
    // refused without a resolve request.
    fake.answer(
        "show",
        &json!({"item": item("7", "applied", Some("STD-02@2"))}),
    );
    let err = fake
        .run(Command::Resolve {
            id: id.clone(),
            resolution: Resolution::Rejected(String::from("no")),
        })
        .unwrap_err();
    assert_eq!(err.code(), "item_closed");
    assert!(!fake.dir().join("req.6").exists());

    fake.answer(
        "show",
        &json!({"error": {"code": "item_not_found", "message": "no item 7"}}),
    );
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "item_not_found"
    );

    assert!(
        !fake.temp.path().join("data").join("store.db").exists(),
        "one backend: the store is never written"
    );
}

#[test]
fn a_draft_reaches_the_backend_under_its_own_token_id_after_canon_checks_it() {
    let fake = Fake::new(30);
    let id: ItemId = "Q-1".parse().unwrap();
    let mut open = item("Q-1", "open", None);
    open["kind"] = json!("correction");
    open["rule"] = json!("new");
    open["quote"] = json!("Asked to say which");
    open["source"] = json!("scribe:standard-1");
    fake.answer("show", &json!({"item": open}));
    let mut drafted = open.clone();
    drafted["state"] = json!("drafted");
    drafted["draft"] = serde_json::from_str(CHANGE).unwrap();
    fake.answer("draft", &json!({"item": drafted}));
    let draft = |json: &str| Command::Draft {
        id: id.clone(),
        input: Input::Json(json.as_bytes().to_vec()),
    };
    let Outcome::Changed { item: changed, .. } = fake.run(draft(CHANGE)).unwrap() else {
        panic!("not a change");
    };
    assert_eq!(
        (changed.id.to_string(), changed.state.name()),
        (String::from("Q-1"), StateName::Drafted)
    );
    let request = fake.request(1);
    assert_eq!(
        (
            &request["op"],
            &request["expect_state"],
            &request["item"]["id"],
            &request["item"]["state"],
            &request["item"]["draft"]["op"]
        ),
        (
            &json!("draft"),
            &json!("open"),
            &json!("Q-1"),
            &json!("drafted"),
            &json!("change")
        )
    );
    assert_eq!(
        (&request["item"]["quote"], &request["item"]["source"]),
        (&json!("Asked to say which"), &json!("scribe:standard-1"))
    );

    // The quote guard checks the draft before the write. A draft whose change
    // carries the quote is refused, while the item still retains it.
    let carrying = CHANGE.replace("Narrower.", "Asked to SAY  which.");
    assert_eq!(
        fake.run(draft(&carrying)).unwrap_err().code(),
        "item_quote_in_draft"
    );
    assert!(!fake.dir().join("req.3").exists(), "show only, no draft");

    // A backend that saw the item change refuses, and canon passes its code.
    fake.answer(
        "draft",
        &json!({"error": {"code": "item_changed", "message": "Q-1 moved"}}),
    );
    assert_eq!(fake.run(draft(CHANGE)).unwrap_err().code(), "item_changed");
}

#[test]
fn a_write_echoes_the_backends_own_updated_byte_for_byte() {
    let fake = Fake::new(30);
    let updated = "2026-12-05T01:00:00.500+01:00";
    let mut open = item("7", "open", None);
    open["updated"] = json!(updated);
    fake.answer("show", &json!({"item": open}));
    fake.answer(
        "resolve",
        &json!({"item": item("7", "rejected", Some("no"))}),
    );
    fake.run(Command::Resolve {
        id: "7".parse().unwrap(),
        resolution: Resolution::Rejected(String::from("no")),
    })
    .unwrap();
    let request = fake.request(1);
    assert_eq!(
        (&request["expect_state"], &request["expect_updated"]),
        (&json!("open"), &json!(updated)),
        "never re-formatted to UTC"
    );
}

#[test]
fn a_failing_or_slow_backend_is_a_typed_error_naming_it() {
    let fake = Fake::new(30);
    let id = ItemId::FIRST;
    std::fs::write(fake.dir().join("exit"), "").unwrap();
    let err = fake.run(Command::Show(id.clone())).unwrap_err();
    assert_eq!(err.code(), "inbox_backend_failed");
    let message = err.to_string();
    assert!(
        message.contains("backend-fake") && message.contains("backend broke"),
        "{message}"
    );
    std::fs::remove_file(fake.dir().join("exit")).unwrap();

    fake.answer("show", &json!({"item": "not an object"}));
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "item_bad"
    );
    fake.answer("show", &json!("garbage"));
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "inbox_backend_failed"
    );
    fake.answer(
        "show",
        &json!({"error": {"code": "disk_full", "message": "no room"}}),
    );
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "inbox_backend_refused"
    );

    std::fs::write(fake.dir().join("sleep"), "").unwrap();
    fake.set_timeout(1);
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "inbox_backend_timeout"
    );
}

#[test]
fn a_lost_reply_from_add_is_an_unknown_outcome_carrying_the_same_key_on_retry() {
    let fake = Fake::new(30);
    fake.answer("add", &json!({"item": item("7", "open", None)}));

    // A deadline stop: the backend may have stored the item.
    std::fs::write(fake.dir().join("sleep"), "").unwrap();
    fake.set_timeout(1);
    let err = fake.run(Command::File(new(Kind::Gap))).unwrap_err();
    assert_eq!(err.code(), "inbox_backend_outcome_unknown");
    assert_eq!(err.kind(), cw_base::Kind::Io);
    let message = err.to_string();
    assert!(
        message.contains("outcome unknown") && message.contains("deadline"),
        "{message}"
    );
    std::fs::remove_file(fake.dir().join("sleep")).unwrap();
    fake.set_timeout(30);

    // A reply that is not JSON is lost as well.
    fake.answer("add", &json!("not an object"));
    let garbled = fake.run(Command::File(new(Kind::Gap))).unwrap_err();
    assert_eq!(garbled.code(), "inbox_backend_outcome_unknown");

    // The retry carries the first attempt's key, and a different item another.
    fake.answer("add", &json!({"item": item("7", "open", None)}));
    fake.run(Command::File(new(Kind::Gap))).unwrap();
    let (first, retry) = (fake.request(0), fake.request(2));
    let key = first["key"].as_str().unwrap();
    assert_eq!(key.len(), 64, "{first}");
    assert_eq!(first["key"], retry["key"]);
    // The item goes with its times, which a backend stores and echoes, but the key leaves them out.
    for field in ["filed", "updated"] {
        assert!(first["item"][field].is_string(), "{field}: {first}");
    }
    let mut other = new(Kind::Gap);
    other.text.push_str(" and more");
    fake.run(Command::File(other)).unwrap();
    assert_ne!(fake.request(3)["key"], first["key"]);

    // A backend that exits non-zero failed outright: no write is in doubt.
    std::fs::write(fake.dir().join("exit"), "").unwrap();
    let failed = fake.run(Command::File(new(Kind::Gap))).unwrap_err();
    assert_eq!(failed.code(), "inbox_backend_failed");
}

#[test]
fn a_deduplicated_add_reply_may_carry_a_state_beyond_open_but_not_another_quote() {
    let fake = Fake::new(30);
    // A retry finds the friction a caller sharing the backend has since drafted or resolved.
    for (state, outcome) in [
        ("drafted", None),
        ("applied", Some("STD-02@2")),
        ("rejected", Some("already covered")),
        ("covered", Some("STD-02 §R1")),
    ] {
        fake.answer("add", &json!({"item": item("7", state, outcome)}));
        let Outcome::Changed { item: filed, .. } = fake.run(Command::File(new(Kind::Gap))).unwrap()
        else {
            panic!("not a change");
        };
        assert_eq!(
            (filed.id.to_string(), filed.state.name().as_str()),
            ("7".to_string(), state)
        );
    }

    // Another quote is still another item.
    let mut other = item("7", "drafted", None);
    other["quote"] = json!("said by someone else");
    other["source"] = json!("scribe:standard-1");
    fake.answer("add", &json!({"item": other}));
    let err = fake.run(Command::File(new(Kind::Gap))).unwrap_err();
    let message = err.to_string();
    assert!(message.contains("another quote than sent"), "{message}");
}

#[test]
fn a_signaled_add_reply_is_unknown_after_the_backend_persists_the_request() {
    let fake = Fake::new(30);
    fake.answer("add", &json!({"item": item("7", "open", None)}));
    std::fs::write(fake.dir().join("signal"), "").unwrap();

    let err = fake.run(Command::File(new(Kind::Gap))).unwrap_err();
    assert_eq!(err.code(), "inbox_backend_outcome_unknown");
    let message = err.to_string();
    assert!(message.contains("exited with a signal"), "{message}");
    assert!(
        message.contains("run `canon inbox list` before filing it again"),
        "{message}"
    );
    assert_eq!(
        std::fs::read_to_string(fake.dir().join("add-side-effect")).unwrap(),
        "persisted\n"
    );
    assert_eq!(fake.request(0)["op"], "add");
}

#[test]
fn a_backend_that_cannot_start_is_a_definite_failure() {
    let fake = Fake::new(30);
    let config = fake.temp.path().join("data").join("config.toml");
    let missing_program = fake.temp.path().join("missing-backend");
    std::fs::write(
        config,
        format!(
            "[inbox]\ncommand = [{:?}]\n",
            missing_program.display().to_string()
        ),
    )
    .unwrap();

    let err = fake.run(Command::File(new(Kind::Gap))).unwrap_err();
    assert_eq!(err.code(), "inbox_backend_failed");
    assert!(err.to_string().contains("could not start"));
}

#[test]
fn a_config_that_does_not_parse_is_refused_by_its_code() {
    let fake = Fake::new(30);
    let config = fake.temp.path().join("data").join("config.toml");
    for bad in [
        "[inbox]\ncommand = []\n",
        "[inbox]\ncommand = [\"x\"]\ntimeout = 0\n",
        "[inbox]\ncommand = [\"x\"]\nenv = [\"NOT-A-NAME\"]\n",
        "[inbox]\ncommand = [\"x\"]\nshell = true\n",
        "[elsewhere]\n",
    ] {
        std::fs::write(&config, bad).unwrap();
        let err = fake.run(Command::Show(ItemId::FIRST)).unwrap_err();
        assert_eq!(err.code(), "host_config_invalid", "{bad}");
    }
    std::fs::write(&config, "").unwrap();
    assert_eq!(
        fake.run(Command::Show(ItemId::FIRST)).unwrap_err().code(),
        "item_not_found",
        "no [inbox]: the store"
    );
}

#[test]
fn a_config_that_is_a_link_or_open_to_others_is_refused_unread() {
    let fake = Fake::new(30);
    let config = fake.temp.path().join("data").join("config.toml");
    for mode in [0o644, 0o640] {
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(mode)).unwrap();
        let err = fake.run(Command::Show(ItemId::FIRST)).unwrap_err();
        assert_eq!(err.code(), "store_permissions", "{mode:o}: {err}");
    }
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
    let real = fake.temp.path().join("real.toml");
    std::fs::rename(&config, &real).unwrap();
    std::os::unix::fs::symlink(&real, &config).unwrap();
    let err = fake.run(Command::Show(ItemId::FIRST)).unwrap_err();
    assert_eq!(err.code(), "store_symlink", "{err}");
    assert!(
        !fake.dir().join("req.0").exists(),
        "the command is never run"
    );
}

#[test]
fn items_left_in_the_store_are_counted_not_read() {
    let fake = Fake::new(30);
    let config = fake.temp.path().join("data").join("config.toml");
    let backend = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, "").unwrap();
    fake.run(Command::File(new(Kind::Gap))).unwrap();
    std::fs::write(&config, backend).unwrap();
    fake.answer("list", &json!({"items": []}));
    let filter = Filter {
        canon: None,
        dir: PathBuf::from("."),
        kind: None,
        state: None,
        all: true,
    };
    let Outcome::Listed(listed) = fake.run(Command::List(filter)).unwrap() else {
        panic!("not a listing");
    };
    assert_eq!((listed.items.len(), listed.shadowed), (0, 1));
    let unresolved = inbox::unresolved(fake.runtime.state(), "house").unwrap();
    assert_eq!((unresolved.gap, unresolved.shadowed), (0, 1));
}

#[test]
fn a_listing_is_lowest_id_first_whatever_order_the_command_answers() {
    let fake = Fake::new(30);
    // Out of order, and numbers compared as numbers: "10" after "2".
    // A token id sorts after every number, as the store's ids do.
    fake.answer(
        "list",
        &json!({
            "items": [
                item("alpha", "open", None),
                item("10", "open", None),
                item("2", "open", None),
                item("7", "open", None)
            ]
        }),
    );
    let filter = Filter {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind: None,
        state: None,
        all: false,
    };
    let Outcome::Listed(listed) = fake.run(Command::List(filter)).unwrap() else {
        panic!("not a listing");
    };
    let ids: Vec<String> = listed
        .items
        .iter()
        .map(|item| item.id.to_string())
        .collect();
    assert_eq!(ids, ["2", "7", "10", "alpha"]);
}

/// `item` with no draft, as a backend that skips the change would answer.
fn draftless(id: &str, state: &str, outcome: Option<&str>) -> Value {
    let mut value = item(id, state, outcome);
    value["draft"] = Value::Null;
    value
}

#[test]
fn a_drafted_or_applied_item_without_a_draft_is_bad_and_never_resolved() {
    let fake = Fake::new(30);
    let mut unpaired = draftless("bad/id", "bad state", None);
    unpaired["quote"] = json!("");
    let mut invalid_time = draftless("5", "drafted", None);
    invalid_time["filed"] = json!("bad time");
    fake.answer(
        "list",
        &json!({
            "items": [
                item("1", "drafted", None),
                draftless("2", "drafted", None),
                draftless("3", "applied", Some("STD-02@2")),
                draftless("4", "open", None),
                invalid_time,
                unpaired
            ]
        }),
    );
    let filter = Filter {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind: None,
        state: None,
        all: true,
    };
    let Outcome::Listed(listed) = fake.run(Command::List(filter)).unwrap() else {
        panic!("not a listing");
    };
    let ids: Vec<String> = listed
        .items
        .iter()
        .map(|item| item.id.to_string())
        .collect();
    assert_eq!(ids, ["1", "4"], "a valid drafted item and an open one stay");
    let expected = [
        ("item 2", InboxError::DraftMissing(StateName::Drafted)),
        ("item 3", InboxError::DraftMissing(StateName::Applied)),
        (
            "item 5",
            InboxError::InvalidTime {
                field: "filed",
                value: String::from("bad time"),
            },
        ),
        ("row 0", InboxError::QuoteUnpaired),
    ];
    assert_eq!(listed.bad.len(), expected.len());
    for (bad, (locator, reason)) in listed.bad.iter().zip(expected) {
        assert_eq!(bad.locator.to_string(), locator);
        assert_eq!(bad.reason, BadRecordReason::Validation(reason));
    }

    // The read before a write refuses it, so no resolve request is sent.
    fake.answer("show", &json!({"item": draftless("2", "drafted", None)}));
    let id: ItemId = "2".parse().unwrap();
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "item_bad"
    );
    let resolve = fake.run(Command::Resolve {
        id,
        resolution: Resolution::Applied(String::from("STD-02@12")),
    });
    assert_eq!(resolve.unwrap_err().code(), "item_bad");
    let sent: Vec<Value> = (0..3)
        .map(|number| fake.request(number)["op"].clone())
        .collect();
    assert_eq!(sent, [json!("list"), json!("show"), json!("show")]);
    assert!(!fake.dir().join("req.3").exists(), "no resolve call");

    fake.answer(
        "show",
        &json!({"item": draftless("3", "applied", Some("STD-02@2"))}),
    );
    let id: ItemId = "3".parse().unwrap();
    assert_eq!(
        fake.run(Command::Show(id.clone())).unwrap_err().code(),
        "item_bad"
    );
    let resolve = fake.run(Command::Resolve {
        id,
        resolution: Resolution::Applied(String::from("STD-02@12")),
    });
    assert_eq!(resolve.unwrap_err().code(), "item_bad");
    assert_eq!(
        fake.request(4)["op"],
        json!("show"),
        "the read before the write"
    );
    assert!(!fake.dir().join("req.5").exists(), "no resolve call");
}
