//! `canon inbox import --from scribe` against a fake scribe: each new entry
//! filed once as a correction, its pickup noted, and a re-run filing
//! nothing twice (design §12.2).

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test writes a fake scribe and its answers; production code may not"
)]

use crate::app::inbox::{self, Command, Imported, Outcome, Scribe};
use crate::{Env, Origin, Runtime, State, Surface};
use canon_store::Store;
use cw_testkit::TempRoot;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

/// A scribe that logs each call and answers `entry list` from `list.json`
/// in its root; `entry pickup` fails while `fail-pickup` exists.
const FAKE_SCRIBE: &str = r#"#!/bin/sh
root="$SCRIBE_ROOT"
if [ "$1" = "--root" ]; then root="$2"; shift 2; fi
printf '%s\n' "$*" >> "$root/calls"
case "$1 $2" in
  "entry list") cat "$root/list.json" ;;
  "entry pickup")
    if [ -e "$root/fail-pickup" ]; then echo "spool locked" >&2; exit 1; fi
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
        let scribe = Scribe {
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

    fn list(&self, entries: &[serde_json::Value]) {
        let listing =
            serde_json::json!({"entries": entries, "total": entries.len(), "truncated": false});
        std::fs::write(self.root().join("list.json"), listing.to_string()).unwrap();
    }

    fn import(&self) -> Result<Imported, &'static str> {
        let command = Command::Import {
            from: self.scribe.clone(),
            canon: Some(String::from("house")),
            dir: PathBuf::from("."),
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
        "action": {"picked_up": picked_up, "pickups": []},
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
    assert!(first.filed.iter().all(|filed| {
        filed
            .unnoted
            .as_deref()
            .is_some_and(|why| why.contains("spool locked"))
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
        (
            "#scribe standard: words of standard-1",
            "scribe:standard-1",
            "new"
        )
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
