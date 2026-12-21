//! STD-04 R23: interruption and migration require private store fixtures unavailable through CLI.
//! The setup flows against a store and a home in a temp root: a store from
//! before setup's table, an update of a file setup wrote, the removal of a
//! file that no longer ships, a provider that fails beside one that
//! installs, pruning that stops at setup's own directory, and a root
//! opened to others refused by a removal.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test lays out a provider's home and reads what setup wrote"
)]

use canon_store::Store;
use canon_store::contract::Kind;
use cw_testkit::TempRoot;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::app::inbox::{self, Filter, NewItem};
use crate::app::setup::provider;
use crate::app::setup::recovery::Decision;
use crate::app::setup::rule::digest;
use crate::app::setup::{self, Command, FileStatus, Outcome, Provider, ProviderState};
use crate::{Env, Origin, Runtime, State, Surface};

/// The skill's entry file under Claude Code's directory.
const SKILL: &str = "skills/canon/SKILL.md";

const RETIRED: &str = "skills/canon/retired.md";

/// A runtime whose `HOME` is a private directory holding `.claude`.
struct Fixture {
    _temp: TempRoot,
    home: PathBuf,
    runtime: Runtime,
    origin: Origin,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempRoot::new("CANON").unwrap();
        let home = temp.path().join("home");
        for dir in [&home, &home.join(".claude")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let data = temp.path().join("data");
        let env = Env::from_vars([("HOME", home.to_str().unwrap())]);
        let runtime = Runtime::new(&data, State::new(Store::open(&data)).with_env(env));
        Self {
            _temp: temp,
            home,
            runtime,
            origin: Origin::new(Surface::CLI, None),
        }
    }

    fn claude(&self) -> PathBuf {
        self.home.join(".claude")
    }

    fn run(&self, command: Command) -> Result<Outcome, &'static str> {
        setup::exec(&self.runtime, &self.origin, command)
            .into_parts()
            .0
            .map_err(|err| err.code())
    }

    fn install(&self) -> Outcome {
        self.run(Command::Install {
            providers: Vec::new(),
        })
        .unwrap()
    }

    fn remove(&self) -> Outcome {
        self.run(Command::Remove {
            providers: Vec::new(),
        })
        .unwrap()
    }

    fn sql(&self, sql: &str) {
        canon_store::test_support::execute(self.runtime.state().store(), sql).unwrap();
    }

    fn set_env(&mut self, vars: &[(&str, &str)]) {
        let data = self._temp.path().join("data");
        let env = Env::from_vars(vars.iter().copied());
        self.runtime = Runtime::new(&data, State::new(Store::open(&data)).with_env(env));
    }

    fn use_claude_config(&mut self, dir: &Path) {
        let home = self.home.to_str().unwrap().to_owned();
        self.set_env(&[
            ("HOME", &home),
            ("CLAUDE_CONFIG_DIR", dir.to_str().unwrap()),
        ]);
    }
}

/// The status of `path` in `provider`'s report.
fn status(outcome: &Outcome, provider: Provider, path: &str) -> Option<FileStatus> {
    outcome
        .providers
        .iter()
        .filter(|report| report.provider == provider)
        .flat_map(|report| report.files.iter())
        .find(|file| file.path == path)
        .map(|file| file.status)
}

fn file_gap(fx: &Fixture) {
    let item = NewItem {
        canon: Some(String::from("house")),
        dir: PathBuf::from("."),
        kind: Kind::Gap,
        rule: String::from("STD-02@1 §R1"),
        repo: None,
        at: None,
        text: String::from("the rule did not say which"),
        quote: None,
        source: None,
    };
    let filed = inbox::exec(&fx.runtime, &fx.origin, inbox::Command::File(item));
    filed.into_parts().0.unwrap();
}

fn inbox_count(fx: &Fixture) -> usize {
    let listed = inbox::exec(
        &fx.runtime,
        &fx.origin,
        inbox::Command::List(Filter {
            canon: Some(String::from("house")),
            dir: PathBuf::from("."),
            kind: None,
            state: None,
            all: true,
        }),
    );
    let outcome = listed.into_parts().0.unwrap();
    let inbox::Outcome::Listed(listed) = outcome else {
        panic!("{outcome:?}");
    };
    listed.items.len()
}

#[test]
fn a_store_from_before_setup_installs_and_removes_and_keeps_its_inbox() {
    let fx = Fixture::new();
    file_gap(&fx);
    fx.sql("DROP TABLE setup_pending; DROP TABLE setup; PRAGMA user_version = 1;");
    let installed = fx.install();
    assert_eq!(
        status(&installed, Provider::Claude, SKILL),
        Some(FileStatus::Created)
    );
    let removed = fx.remove();
    assert_eq!(
        status(&removed, Provider::Claude, SKILL),
        Some(FileStatus::Removed)
    );
    assert!(!fx.claude().join("skills/canon").exists());
    assert_eq!(inbox_count(&fx), 1);
}

#[test]
fn a_file_setup_wrote_is_updated_when_another_version_ships() {
    let fx = Fixture::new();
    file_gap(&fx);
    fx.install();
    let skill = fx.claude().join(SKILL);
    let shipped = std::fs::read(&skill).unwrap();
    std::fs::write(&skill, "an older skill\n").unwrap();
    fx.sql(&format!(
        "UPDATE setup SET digest = '{}' WHERE path = '{SKILL}';",
        digest(b"an older skill\n")
    ));
    fx.sql("DROP TABLE setup_pending; PRAGMA user_version = 2;");
    let again = fx.install();
    assert_eq!(inbox_count(&fx), 1);
    assert_eq!(
        status(&again, Provider::Claude, SKILL),
        Some(FileStatus::Updated)
    );
    assert_eq!(std::fs::read(&skill).unwrap(), shipped);
}

#[test]
fn a_file_that_no_longer_ships_is_removed_on_a_rerun() {
    let fx = Fixture::new();
    fx.install();
    let retired = "skills/canon/references/retired.md";
    std::fs::write(fx.claude().join(retired), "retired\n").unwrap();
    fx.sql(&format!(
        "INSERT INTO setup VALUES ('claude', '{}', '{retired}', '{}', '0.0.1');",
        fx.claude().display(),
        digest(b"retired\n")
    ));
    let again = fx.install();
    assert_eq!(
        status(&again, Provider::Claude, retired),
        Some(FileStatus::Removed)
    );
    assert!(!fx.claude().join(retired).exists());
    assert_eq!(status(&fx.install(), Provider::Claude, retired), None);
}

#[test]
fn a_failing_provider_is_skipped_and_the_others_are_recorded() {
    let fx = Fixture::new();
    let codex = fx.home.join(".codex");
    std::fs::create_dir(&codex).unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Codex's skill directory, which setup cannot write into.
    let locked = fx.home.join(".agents/skills/canon");
    std::fs::create_dir_all(&locked).unwrap();
    set_mode(&locked, 0o555);
    let installed = fx.install();
    let report = |provider| {
        installed
            .providers
            .iter()
            .find(|report| report.provider == provider)
            .unwrap()
            .clone()
    };
    assert_eq!(report(Provider::Claude).state, ProviderState::Installed);
    let codex_report = report(Provider::Codex);
    assert_eq!(codex_report.state, ProviderState::Skipped);
    assert!(codex_report.reason.is_some(), "{codex_report:?}");
    set_mode(&locked, 0o755);
    // Claude's receipt was committed, so removal finds its files.
    let removed = fx.remove();
    assert_eq!(
        status(&removed, Provider::Claude, SKILL),
        Some(FileStatus::Removed)
    );
}

#[test]
fn removal_prunes_only_setups_own_directory() {
    let fx = Fixture::new();
    fx.install();
    fx.remove();
    assert!(!fx.claude().join("skills/canon").exists());
    assert!(fx.claude().join("skills").is_dir());
}

#[test]
fn a_removal_leaves_a_root_others_can_write_to() {
    let fx = Fixture::new();
    fx.install();
    set_mode(&fx.claude(), 0o777);
    let refused = fx.run(Command::Remove {
        providers: Vec::new(),
    });
    assert_eq!(refused.unwrap_err(), "setup_conflict");
    assert!(fx.claude().join(SKILL).is_file());
    set_mode(&fx.claude(), 0o755);
    assert_eq!(
        status(&fx.remove(), Provider::Claude, SKILL),
        Some(FileStatus::Removed)
    );
}

fn set_mode(dir: &Path, mode: u32) {
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn interrupt_after_remove_rename(_aside: &Path) {
    panic!("interrupt removal after its rename");
}

fn interrupt_after_last_remove_rename(aside: &Path) {
    let Some(parent) = aside.parent() else {
        return;
    };
    if parent.ends_with("references")
        && std::fs::read_dir(parent)
            .map(|entries| entries.count())
            .unwrap_or_default()
            == 1
    {
        panic!("interrupt removal after the last rename");
    }
}

fn interrupt_historical_removal(fx: &mut Fixture) -> PathBuf {
    fx.install();
    let active = fx.home.join("active-claude");
    std::fs::create_dir(&active).unwrap();
    set_mode(&active, 0o755);
    std::fs::write(active.join("unrelated"), "leave me").unwrap();
    fx.use_claude_config(&active);
    crate::worktree::install_before_compare(Some(interrupt_after_remove_rename));
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fx.remove()));
    crate::worktree::install_before_compare(None);
    assert!(interrupted.is_err());
    assert_eq!(
        fx.runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .pending()
            .unwrap()
            .len(),
        1
    );
    active
}

#[test]
fn interrupted_historical_removal_resumes_with_the_same_active_config() {
    let mut fx = Fixture::new();
    let active = interrupt_historical_removal(&mut fx);
    let outcome = fx.remove();
    assert_eq!(outcome.providers.len(), 1);
    assert_eq!(outcome.providers[0].root, fx.claude());
    assert_eq!(outcome.providers[0].state, ProviderState::Removed);
    assert!(!fx.claude().join("skills/canon").exists());
    assert_eq!(
        std::fs::read(active.join("unrelated")).unwrap(),
        b"leave me"
    );
    let store = fx.runtime.state().store().read().unwrap();
    assert!(store.setup().pending().unwrap().is_empty());
    assert!(store.setup().all().unwrap().is_empty());
}

#[test]
fn historical_removal_refuses_unsafe_or_replaced_root() {
    let mut fx = Fixture::new();
    let active = interrupt_historical_removal(&mut fx);
    let original = fx.home.join("saved-claude");
    let refuse = || {
        assert_eq!(
            fx.run(Command::Remove { providers: vec![] }).unwrap_err(),
            "setup_conflict"
        );
        assert_eq!(
            fx.runtime
                .state()
                .store()
                .read()
                .unwrap()
                .setup()
                .pending()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            std::fs::read(active.join("unrelated")).unwrap(),
            b"leave me"
        );
    };
    set_mode(&fx.claude(), 0o777);
    refuse();
    set_mode(&fx.claude(), 0o755);
    std::fs::rename(fx.claude(), &original).unwrap();
    std::os::unix::fs::symlink(&original, fx.claude()).unwrap();
    refuse();
    std::fs::remove_file(fx.claude()).unwrap();
    std::fs::create_dir(fx.claude()).unwrap();
    std::fs::write(fx.claude().join("unrelated"), "replacement").unwrap();
    refuse();
    assert_eq!(
        std::fs::read(fx.claude().join("unrelated")).unwrap(),
        b"replacement"
    );
    std::fs::remove_file(fx.claude().join("unrelated")).unwrap();
    std::fs::remove_dir(fx.claude()).unwrap();
    std::fs::rename(original, fx.claude()).unwrap();
    fx.remove();
    assert!(!fx.claude().join("skills/canon").exists());
    assert!(
        fx.runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .pending()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn failed_receipt_commit_is_recovered_before_remove() {
    let fx = Fixture::new();
    fx.sql(
        "CREATE TRIGGER interrupt BEFORE INSERT ON setup BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    );
    assert!(fx.run(Command::Install { providers: vec![] }).is_err());
    assert!(fx.claude().join(SKILL).exists());
    let bytes = std::fs::read(fx.claude().join(SKILL)).unwrap();
    for _ in 0..2 {
        assert!(fx.run(Command::Remove { providers: vec![] }).is_err());
        assert_eq!(std::fs::read(fx.claude().join(SKILL)).unwrap(), bytes);
    }
    fx.sql("DROP TRIGGER interrupt;");
    fx.remove();
    assert!(!fx.claude().join(SKILL).exists());
}

#[test]
fn interrupted_file_removal_recovers_its_decided_aside() {
    let fx = Fixture::new();
    fx.install();
    crate::worktree::install_before_compare(Some(interrupt_after_remove_rename));
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fx.remove()));
    crate::worktree::install_before_compare(None);
    assert!(interrupted.is_err());
    assert!(!fx.claude().join(SKILL).exists());
    assert_eq!(
        std::fs::read_dir(fx.claude().join("skills/canon"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".del"))
            .count(),
        1
    );

    let recovered = fx.remove();
    assert_eq!(recovered.providers.len(), 1);
    assert_eq!(recovered.providers[0].provider, Provider::Claude);
    assert_eq!(recovered.providers[0].state, ProviderState::Removed);
    assert_eq!(recovered.next, ["claude mcp remove --scope user canon"]);
    assert!(!fx.claude().join("skills/canon").exists());
    assert!(
        fx.runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .all()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn recovered_removals_report_each_provider_and_cleanup_once() {
    for (replayed, mixed) in [
        (Provider::Claude, false),
        (Provider::Codex, false),
        (Provider::Claude, true),
        (Provider::Codex, true),
    ] {
        let fx = Fixture::new();
        std::fs::create_dir(fx.home.join(".codex")).unwrap();
        std::fs::create_dir_all(fx.home.join(".agents/skills")).unwrap();
        for dir in [".codex", ".agents", ".agents/skills"] {
            set_mode(&fx.home.join(dir), 0o755);
        }
        let providers = if mixed {
            vec![Provider::Claude, Provider::Codex]
        } else {
            vec![replayed]
        };
        fx.run(Command::Install { providers }).unwrap();
        crate::worktree::install_before_compare(Some(interrupt_after_remove_rename));
        let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            fx.run(Command::Remove {
                providers: vec![replayed],
            })
        }));
        crate::worktree::install_before_compare(None);
        assert!(interrupted.is_err());

        let outcome = fx.remove();
        let expected = if mixed { 2 } else { 1 };
        assert_eq!(outcome.providers.len(), expected, "{replayed:?}, {mixed}");
        assert!(
            outcome
                .providers
                .iter()
                .any(|report| report.provider == replayed)
        );
        if mixed {
            assert_eq!(outcome.providers[0].provider, Provider::Claude);
            assert_eq!(outcome.providers[1].provider, Provider::Codex);
        }
        for report in &outcome.providers {
            assert_eq!(report.state, ProviderState::Removed);
            assert!(!report.files.is_empty());
            let command = match report.provider {
                Provider::Claude => "claude mcp remove --scope user canon",
                Provider::Codex => "codex mcp remove canon",
                Provider::Antigravity => panic!("unexpected provider"),
            };
            assert_eq!(
                outcome.next.iter().filter(|step| *step == command).count(),
                1
            );
        }
        assert_eq!(outcome.next.len(), expected);
    }
}

#[test]
fn recovered_and_fresh_roots_share_one_cleanup_instruction() {
    let fx = Fixture::new();
    fx.install();
    let receipt = fx
        .runtime
        .state()
        .store()
        .read()
        .unwrap()
        .setup()
        .all()
        .unwrap();
    let recorded = receipt
        .into_iter()
        .map(|row| (row.path.clone(), row))
        .collect();
    let pending = Decision::remove(Provider::Claude, fx.claude(), recorded)
        .unwrap()
        .pending()
        .unwrap();
    fx.runtime
        .state()
        .store()
        .write(|tx| tx.setup().decide(&pending))
        .unwrap();

    let other = fx.home.join("other");
    std::fs::create_dir_all(other.join("skills/canon")).unwrap();
    for dir in [&other, &other.join("skills"), &other.join("skills/canon")] {
        set_mode(dir, 0o755);
    }
    std::fs::write(other.join(RETIRED), "retired\n").unwrap();
    fx.sql(&format!(
        "INSERT INTO setup VALUES ('claude', '{}', '{RETIRED}', '{}', '0.0.1');",
        other.display(),
        digest(b"retired\n")
    ));

    let outcome = fx.remove();
    assert_eq!(outcome.providers.len(), 2);
    let recovered = outcome
        .providers
        .iter()
        .find(|report| report.root == fx.claude())
        .unwrap();
    let fresh = outcome
        .providers
        .iter()
        .find(|report| report.root == other)
        .unwrap();
    assert_eq!(recovered.state, ProviderState::Removed);
    assert_eq!(fresh.state, ProviderState::Removed);
    assert!(
        recovered
            .files
            .iter()
            .any(|file| file.path == SKILL && file.status == FileStatus::Removed)
    );
    assert!(
        fresh
            .files
            .iter()
            .any(|file| file.path == RETIRED && file.status == FileStatus::Removed)
    );
    assert_eq!(outcome.next, ["claude mcp remove --scope user canon"]);
}

#[test]
fn removal_does_not_claim_a_preexisting_recovery_name() {
    let fx = Fixture::new();
    fx.install();
    let receipt = fx
        .runtime
        .state()
        .store()
        .read()
        .unwrap()
        .setup()
        .all()
        .unwrap();
    let recorded = receipt
        .into_iter()
        .filter(|row| row.provider == Provider::Claude.name())
        .map(|row| (row.path.clone(), row))
        .collect();
    let decision = Decision::remove(Provider::Claude, fx.claude(), recorded).unwrap();
    let pending = decision.pending().unwrap();
    let aside = crate::app::setup::file::removal_aside(Provider::Claude, &pending.digest, SKILL);
    let expected = std::fs::read(fx.claude().join(SKILL)).unwrap();
    std::fs::write(fx.claude().join(&aside), &expected).unwrap();

    assert_eq!(
        fx.run(Command::Remove {
            providers: Vec::new()
        })
        .unwrap_err(),
        "setup_conflict"
    );
    assert_eq!(std::fs::read(fx.claude().join(SKILL)).unwrap(), expected);
    assert_eq!(std::fs::read(fx.claude().join(aside)).unwrap(), expected);
    assert!(
        fx.runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .pending()
            .unwrap()
            .is_empty()
    );
}

fn interrupt_install(fx: &Fixture) {
    let mut target = provider::target(fx.runtime.state().env(), Provider::Claude).unwrap();
    target.files = vec![(SKILL.into(), b"old"), (RETIRED.into(), b"retired")];
    let pending = Decision::install(&target, Default::default())
        .unwrap()
        .pending()
        .unwrap();
    fx.runtime
        .state()
        .store()
        .write(|tx| tx.setup().decide(&pending))
        .unwrap();
}

#[test]
fn failed_recovery_reports_the_pending_root_beside_a_successful_provider() {
    for case in ["moved", "missing_home", "bad_digest", "unparseable"] {
        let mut fx = Fixture::new();
        interrupt_install(&fx);
        std::fs::create_dir(fx.home.join(".codex")).unwrap();
        std::fs::create_dir_all(fx.home.join(".agents/skills")).unwrap();
        for dir in [".codex", ".agents", ".agents/skills"] {
            set_mode(&fx.home.join(dir), 0o755);
        }
        fx.run(Command::Install {
            providers: vec![Provider::Codex],
        })
        .unwrap();
        let active = fx.home.join("other-claude");
        std::fs::create_dir(&active).unwrap();
        fx.use_claude_config(&active);
        match case {
            "missing_home" => {
                let data = fx._temp.path().join("data");
                fx.runtime = Runtime::new(
                    &data,
                    State::new(Store::open(&data))
                        .with_env(Env::from_vars([] as [(&str, &str); 0])),
                );
            }
            "bad_digest" => fx.sql("UPDATE setup_pending SET digest = 'wrong'"),
            "unparseable" => fx.sql("UPDATE setup_pending SET decision = '{}'"),
            "moved" => {}
            _ => unreachable!(),
        }

        let outcome = fx.remove();
        let claude = outcome
            .providers
            .iter()
            .find(|report| report.provider == Provider::Claude)
            .unwrap();
        assert_eq!(claude.state, ProviderState::Skipped, "{case}");
        assert_eq!(
            claude.root,
            if case == "unparseable" {
                active
            } else {
                fx.claude()
            },
            "{case}"
        );
        assert!(
            claude
                .reason
                .as_deref()
                .unwrap()
                .starts_with("setup_conflict:")
        );
        assert!(
            outcome
                .providers
                .iter()
                .any(|report| report.provider == Provider::Codex
                    && report.state == ProviderState::Removed),
            "{case}"
        );
    }
}

#[test]
fn changed_payload_recovers_before_first_file_after_one_and_after_all() {
    for count in 0..=2 {
        let fx = Fixture::new();
        interrupt_install(&fx);
        std::fs::create_dir_all(fx.claude().join("skills/canon")).unwrap();
        set_mode(&fx.claude().join("skills"), 0o755);
        for (path, bytes) in [(SKILL, "old"), (RETIRED, "retired")]
            .into_iter()
            .take(count)
        {
            std::fs::write(fx.claude().join(path), bytes).unwrap();
        }
        let outcome = fx.install();
        assert_eq!(
            status(&outcome, Provider::Claude, SKILL),
            Some(FileStatus::Updated)
        );
        assert_eq!(
            status(&outcome, Provider::Claude, RETIRED),
            Some(FileStatus::Removed)
        );
        assert!(!fx.claude().join(RETIRED).exists());
        assert_eq!(
            status(&fx.install(), Provider::Claude, SKILL),
            Some(FileStatus::Unchanged)
        );
        fx.remove();
        assert!(fx.remove().providers.is_empty());
    }
}

#[test]
fn interrupted_removal_replays_only_matching_files_before_install() {
    let fx = Fixture::new();
    interrupt_install(&fx);
    fx.sql("CREATE TRIGGER stop BEFORE DELETE ON setup BEGIN SELECT RAISE(ABORT, 'stop'); END;");
    assert!(fx.run(Command::Remove { providers: vec![] }).is_err());
    fx.sql("DROP TRIGGER stop;");
    // Restore one pre-removal file and put an edit at the other path.
    std::fs::create_dir_all(fx.claude().join("skills/canon")).unwrap();
    set_mode(&fx.claude().join("skills"), 0o755);
    std::fs::write(fx.claude().join(RETIRED), "retired").unwrap();
    std::fs::write(fx.claude().join(SKILL), "my edit").unwrap();
    assert!(
        fx.runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .all()
            .unwrap()
            .is_empty()
    );
    let outcome = fx.install();
    assert_eq!(status(&outcome, Provider::Claude, RETIRED), None);
    assert!(!fx.claude().join(RETIRED).exists());
    assert_eq!(std::fs::read(fx.claude().join(SKILL)).unwrap(), b"my edit");
}

#[test]
fn corrupt_or_incomplete_decisions_stay_pending() {
    for change in [
        "digest = 'wrong'".to_owned(),
        format!("decision = '{{}}', digest = '{}'", digest(b"{}")),
    ] {
        let fx = Fixture::new();
        interrupt_install(&fx);
        fx.sql(&format!("UPDATE setup_pending SET {change}"));
        for command in [
            Command::Install { providers: vec![] },
            Command::Remove { providers: vec![] },
        ] {
            assert_eq!(fx.run(command).unwrap_err(), "setup_conflict");
            assert!(!fx.claude().join("skills").exists());
            assert_eq!(
                fx.runtime
                    .state()
                    .store()
                    .read()
                    .unwrap()
                    .setup()
                    .pending()
                    .unwrap()
                    .len(),
                1
            );
        }
    }
}

#[test]
fn replay_requires_the_original_closed_directory() {
    let fx = Fixture::new();
    interrupt_install(&fx);
    let original = fx.home.join("saved");
    let refuse = || {
        assert_eq!(
            fx.run(Command::Install { providers: vec![] }).unwrap_err(),
            "setup_conflict"
        );
        assert!(!fx.claude().join("skills").exists());
    };
    set_mode(&fx.claude(), 0o777);
    refuse();
    set_mode(&fx.claude(), 0o755);
    std::fs::rename(fx.claude(), &original).unwrap();
    std::os::unix::fs::symlink(&original, fx.claude()).unwrap();
    refuse();
    std::fs::remove_file(fx.claude()).unwrap();
    std::fs::create_dir(fx.claude()).unwrap();
    refuse();
    std::fs::remove_dir(fx.claude()).unwrap();
    std::fs::rename(original, fx.claude()).unwrap();
    assert_eq!(
        status(&fx.install(), Provider::Claude, SKILL),
        Some(FileStatus::Updated)
    );
}

#[test]
fn pending_removal_recovers_when_recorded_file_and_subtree_are_symlinks() {
    let fx = Fixture::new();
    fx.install();
    let receipt = fx
        .runtime
        .state()
        .store()
        .read()
        .unwrap()
        .setup()
        .all()
        .unwrap();
    let recorded = receipt
        .into_iter()
        .filter(|row| row.provider == Provider::Claude.name())
        .map(|row| (row.path.clone(), row))
        .collect();
    let pending = Decision::remove(Provider::Claude, fx.claude(), recorded)
        .unwrap()
        .pending()
        .unwrap();
    fx.runtime
        .state()
        .store()
        .write(|tx| tx.setup().decide(&pending))
        .unwrap();

    let elsewhere = fx.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let target_file = elsewhere.join("mine.md");
    std::fs::write(&target_file, "mine\n").unwrap();
    let target_sub = elsewhere.join("amend.md");
    std::fs::write(&target_sub, "kept\n").unwrap();
    let skill_md = fx.claude().join(SKILL);
    std::fs::remove_file(&skill_md).unwrap();
    std::os::unix::fs::symlink(&target_file, &skill_md).unwrap();
    let references = fx.claude().join("skills/canon/references");
    std::fs::remove_dir_all(&references).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &references).unwrap();

    let outcome = fx.remove();
    assert_eq!(outcome.providers.len(), 1);
    assert_eq!(outcome.next, ["claude mcp remove --scope user canon"]);
    let files = &outcome.providers[0].files;
    assert_eq!(files.iter().filter(|file| file.path == SKILL).count(), 1);
    assert_eq!(
        status(&outcome, Provider::Claude, SKILL),
        Some(FileStatus::Preserved)
    );
    assert_eq!(
        status(
            &outcome,
            Provider::Claude,
            "skills/canon/references/amend.md"
        ),
        Some(FileStatus::Preserved)
    );
    assert_eq!(
        status(&outcome, Provider::Claude, "skills/canon/evals/cases.md"),
        Some(FileStatus::Removed)
    );
    assert!(skill_md.is_symlink());
    assert!(references.is_symlink());
    assert_eq!(std::fs::read_to_string(&target_file).unwrap(), "mine\n");
    assert_eq!(std::fs::read_to_string(&target_sub).unwrap(), "kept\n");
    assert!(!fx.claude().join("skills/canon/evals").exists());
    let store = fx.runtime.state().store().read().unwrap();
    assert!(store.setup().pending().unwrap().is_empty());
    let remaining: Vec<_> = store
        .setup()
        .all()
        .unwrap()
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert!(remaining.contains(&SKILL.to_owned()), "{remaining:?}");
    assert!(
        !remaining.contains(&"skills/canon/evals/cases.md".to_owned()),
        "{remaining:?}"
    );
}

#[test]
fn interrupted_aside_recovery_handles_a_symlink_at_the_target_path() {
    let fx = Fixture::new();
    fx.install();
    crate::worktree::install_before_compare(Some(interrupt_after_remove_rename));
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fx.remove()));
    crate::worktree::install_before_compare(None);
    assert!(interrupted.is_err());

    let elsewhere = fx.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let target = elsewhere.join("mine.md");
    std::fs::write(&target, "mine\n").unwrap();
    let skill_md = fx.claude().join(SKILL);
    std::os::unix::fs::symlink(&target, &skill_md).unwrap();

    let outcome = fx.remove();
    assert_eq!(
        status(&outcome, Provider::Claude, SKILL),
        Some(FileStatus::Preserved)
    );
    assert_eq!(
        status(
            &outcome,
            Provider::Claude,
            "skills/canon/references/amend.md"
        ),
        Some(FileStatus::Removed)
    );
    assert_eq!(
        status(&outcome, Provider::Claude, "skills/canon/evals/cases.md"),
        Some(FileStatus::Removed)
    );
    assert!(skill_md.is_symlink());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine\n");
    assert!(!fx.claude().join("skills/canon/references").exists());
    assert_eq!(
        std::fs::read_dir(fx.claude().join("skills/canon"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".del"))
            .count(),
        0
    );
    assert!(
        fx.runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .pending()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn interrupted_last_removal_aside_replays_to_pruned_tree() {
    let fx = Fixture::new();
    fx.install();
    crate::worktree::install_before_compare(Some(interrupt_after_last_remove_rename));
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fx.remove()));
    crate::worktree::install_before_compare(None);
    assert!(interrupted.is_err());

    let references = fx.claude().join("skills/canon/references");
    assert!(references.is_dir());
    assert_eq!(
        std::fs::read_dir(&references)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".del"))
            .count(),
        1
    );
    assert!(!fx.claude().join(SKILL).exists());
    assert!(!fx.claude().join("skills/canon/evals").exists());

    let recovered = fx.remove();
    assert_eq!(recovered.providers.len(), 1);
    assert_eq!(recovered.providers[0].provider, Provider::Claude);
    assert_eq!(recovered.providers[0].state, ProviderState::Removed);
    assert!(!fx.claude().join("skills/canon").exists());
    assert!(fx.claude().join("skills").is_dir());
    let store = fx.runtime.state().store().read().unwrap();
    assert!(store.setup().pending().unwrap().is_empty());
    assert!(store.setup().all().unwrap().is_empty());
}

#[test]
fn retry_after_last_unlink_before_prune_finishes_bounded_cleanup() {
    for with_unowned_inside in [false, true] {
        let fx = Fixture::new();
        fx.install();
        let outside = fx.claude().join("skills/outside.md");
        std::fs::write(&outside, "outside\n").unwrap();
        let inside = fx.claude().join("skills/canon/notes.md");
        if with_unowned_inside {
            std::fs::write(&inside, "mine\n").unwrap();
        }
        let file_count = u32::try_from(
            provider::target(fx.runtime.state().env(), Provider::Claude)
                .unwrap()
                .files
                .len(),
        )
        .unwrap();
        crate::worktree::fail_sync_at(Some(file_count));
        let err = fx
            .run(Command::Remove {
                providers: Vec::new(),
            })
            .unwrap_err();
        crate::worktree::fail_sync_at(None);
        assert_eq!(err, "io_failed");

        let references = fx.claude().join("skills/canon/references");
        assert!(references.is_dir());
        assert_eq!(std::fs::read_dir(&references).unwrap().count(), 0);
        assert_eq!(
            fx.runtime
                .state()
                .store()
                .read()
                .unwrap()
                .setup()
                .pending()
                .unwrap()
                .len(),
            1
        );

        let recovered = fx.remove();
        assert_eq!(recovered.providers.len(), 1);
        assert_eq!(recovered.providers[0].state, ProviderState::Removed);
        assert!(!references.exists());
        if with_unowned_inside {
            assert!(fx.claude().join("skills/canon").is_dir());
            assert_eq!(std::fs::read_to_string(&inside).unwrap(), "mine\n");
        } else {
            assert!(!fx.claude().join("skills/canon").exists());
        }
        assert!(fx.claude().join("skills").is_dir());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "outside\n");
        let store = fx.runtime.state().store().read().unwrap();
        assert!(store.setup().pending().unwrap().is_empty());
        assert!(store.setup().all().unwrap().is_empty());
    }
}

#[test]
fn historical_claude_removal_and_replay_refuse_writable_or_linked_skills_dir() {
    // Fresh removal when CLAUDE_CONFIG_DIR moved and `<historical-root>/skills` is 0o777.
    let mut fx = Fixture::new();
    fx.install();
    let active = fx.home.join("active-claude");
    std::fs::create_dir(&active).unwrap();
    set_mode(&active, 0o755);
    fx.use_claude_config(&active);
    let historical_skills = fx.claude().join("skills");
    set_mode(&historical_skills, 0o777);
    assert_eq!(
        fx.run(Command::Remove {
            providers: Vec::new(),
        })
        .unwrap_err(),
        "setup_conflict"
    );
    assert!(fx.claude().join(SKILL).is_file());
    set_mode(&historical_skills, 0o755);

    // Replayed removal when CLAUDE_CONFIG_DIR moved and `<historical-root>/skills`
    // is 0o777 or a symlink.
    let mut replay_fx = Fixture::new();
    let replay_active = interrupt_historical_removal(&mut replay_fx);
    let replay_skills = replay_fx.claude().join("skills");
    set_mode(&replay_skills, 0o777);
    assert_eq!(
        replay_fx
            .run(Command::Remove {
                providers: Vec::new(),
            })
            .unwrap_err(),
        "setup_conflict"
    );
    assert_eq!(
        replay_fx
            .runtime
            .state()
            .store()
            .read()
            .unwrap()
            .setup()
            .pending()
            .unwrap()
            .len(),
        1
    );
    assert!(replay_active.is_dir());

    set_mode(&replay_skills, 0o755);
    let saved_skills = replay_fx.home.join("saved-skills");
    std::fs::rename(&replay_skills, &saved_skills).unwrap();
    std::os::unix::fs::symlink(&saved_skills, &replay_skills).unwrap();
    assert_eq!(
        replay_fx
            .run(Command::Remove {
                providers: Vec::new(),
            })
            .unwrap_err(),
        "setup_conflict"
    );
    std::fs::remove_file(&replay_skills).unwrap();
    std::fs::rename(&saved_skills, &replay_skills).unwrap();
    let outcome = replay_fx.remove();
    assert_eq!(outcome.providers[0].state, ProviderState::Removed);
    assert!(!replay_fx.claude().join("skills/canon").exists());
}

#[test]
fn historical_antigravity_and_codex_removals_guard_full_chains() {
    // Antigravity: historical root `~/.gemini` with `HOME` moved/unset checks
    // `root`, `config`, `config/plugins`.
    let mut fx = Fixture::new();
    let gemini = fx.home.join(".gemini");
    std::fs::create_dir(&gemini).unwrap();
    set_mode(&gemini, 0o755);
    fx.run(Command::Install {
        providers: vec![Provider::Antigravity],
    })
    .unwrap();
    fx.set_env(&[]);
    let config = gemini.join("config");
    let plugins = config.join("plugins");
    for guarded_dir in [&config, &plugins] {
        set_mode(guarded_dir, 0o777);
        assert_eq!(
            fx.run(Command::Remove {
                providers: vec![Provider::Antigravity],
            })
            .unwrap_err(),
            "setup_conflict"
        );
        assert!(plugins.join("canon/plugin.json").is_file());
        set_mode(guarded_dir, 0o755);
    }
    let removed = fx
        .run(Command::Remove {
            providers: vec![Provider::Antigravity],
        })
        .unwrap();
    assert_eq!(removed.providers[0].state, ProviderState::Removed);
    assert!(!plugins.join("canon").exists());

    // Codex: historical root `<home>/.agents/skills` with `HOME` moved/unset
    // checks `HOME`, `.agents`, `.agents/skills`.
    let mut codex_fx = Fixture::new();
    let codex_home = codex_fx.home.join(".codex");
    std::fs::create_dir(&codex_home).unwrap();
    set_mode(&codex_home, 0o755);
    codex_fx
        .run(Command::Install {
            providers: vec![Provider::Codex],
        })
        .unwrap();
    let other_home = codex_fx._temp.path().join("other-home");
    std::fs::create_dir(&other_home).unwrap();
    set_mode(&other_home, 0o755);
    codex_fx.set_env(&[("HOME", other_home.to_str().unwrap())]);
    let agents = codex_fx.home.join(".agents");
    let skills = agents.join("skills");
    for guarded_dir in [&codex_fx.home, &agents, &skills] {
        set_mode(guarded_dir, 0o777);
        assert_eq!(
            codex_fx
                .run(Command::Remove {
                    providers: vec![Provider::Codex],
                })
                .unwrap_err(),
            "setup_conflict"
        );
        assert!(skills.join("canon/SKILL.md").is_file());
        set_mode(guarded_dir, 0o755);
    }

    // Replayed Codex removal with unset `HOME` also checks `.agents`.
    codex_fx.set_env(&[]);
    crate::worktree::install_before_compare(Some(interrupt_after_remove_rename));
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        codex_fx.run(Command::Remove {
            providers: vec![Provider::Codex],
        })
    }));
    crate::worktree::install_before_compare(None);
    assert!(interrupted.is_err());
    set_mode(&agents, 0o777);
    assert_eq!(
        codex_fx
            .run(Command::Remove {
                providers: vec![Provider::Codex],
            })
            .unwrap_err(),
        "setup_conflict"
    );
    set_mode(&agents, 0o755);
    let codex_removed = codex_fx
        .run(Command::Remove {
            providers: vec![Provider::Codex],
        })
        .unwrap();
    assert_eq!(codex_removed.providers[0].state, ProviderState::Removed);
    assert!(!skills.join("canon").exists());

    // Codex historical root not structured under `.agents/skills` falls back to checking `[root]`.
    let custom_root = PathBuf::from("/tmp/custom-codex-root");
    assert_eq!(
        provider::removal_guarded(
            &Env::from_vars([] as [(&str, &str); 0]),
            Provider::Codex,
            &custom_root,
        ),
        vec![custom_root]
    );
}
