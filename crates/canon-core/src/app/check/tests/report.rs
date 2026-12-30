//! Regression coverage for `check --by-rule`'s generation window: the rule
//! list is read before the scan, synchronized through the worktree's
//! post-stamp probe so a vendored generation switch lands between them.
//! STD-04 R23: stamp-race interleaving needs the post-stamp probe unavailable via CLI.

#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture repositories and files; production code may not"
)]

use canon_store::Store;
use cw_testkit::TempRoot;
use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::app::check::{self, Command, Outcome};
use crate::app::sync;
use crate::format::config;
use crate::worktree::{clear_after_stamp, install_after_stamp};
use crate::{Kind, Origin, Runtime, State, Surface};

/// The system's program directories, where the test finds `git`.
const SEARCH_PATH: &str = "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin";

/// The fixture canon: STD-02 R1 is scripted, R2 is review-only.
const CANON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon");

/// Clears the thread-local stamp probe, even on panic.
struct ClearAfterStamp;

impl Drop for ClearAfterStamp {
    fn drop(&mut self) {
        clear_after_stamp();
    }
}

/// Copy `from` to `to`, recursively.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Run `git args` in `dir`, for at most a minute, requiring success.
fn git(temp: &TempRoot, dir: &Path, args: &[&str]) {
    let mut command = temp.command("git");
    command
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args);
    let ran = cw_supervise::Run::new(command, std::time::Duration::from_secs(60))
        .run()
        .unwrap();
    assert!(
        matches!(ran.end, cw_supervise::End::Exited(status) if status.success()),
        "git {args:?}: {:?} {}",
        ran.end,
        String::from_utf8_lossy(&ran.stderr.bytes)
    );
}

/// Build a synced adopter of `STD-02` whose `src/main.rs` is clean, so the
/// scripted R1 reports no finding.
fn synced_adopter(temp: &TempRoot) -> (Runtime, PathBuf) {
    let canon = temp.path().join("canon");
    copy(Path::new(CANON), &canon);
    git(temp, &canon, &["init", "-q", "-b", "main"]);
    git(temp, &canon, &["add", "-A"]);
    git(temp, &canon, &["commit", "-qm", "canon v1"]);

    let adopter = temp.path().join("adopter");
    std::fs::create_dir_all(adopter.join("src")).unwrap();
    std::fs::write(
        adopter.join(config::FILE),
        format!(
            "[adopt]\ncanon = {:?}\nstandards = [\"STD-02\"]\n",
            canon.display().to_string()
        ),
    )
    .unwrap();
    std::fs::write(adopter.join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(adopter.join("src/main.rs"), "fn main() {}\n").unwrap();
    git(temp, &adopter, &["init", "-q", "-b", "main"]);

    let data = temp.path().join("data");
    let state = State::new(Store::open(&data)).with_search_path(Some(OsString::from(SEARCH_PATH)));
    let runtime = Runtime::new(&data, state);
    let origin = Origin::new(Surface::CLI, None);
    sync::exec(
        &runtime,
        &origin,
        sync::Command::Vendor {
            root: adopter.clone(),
            to: None,
            canon: Some(canon),
            mirrors: None,
            effect: sync::Effect::Write,
        },
    )
    .into_parts()
    .0
    .unwrap();
    (runtime, adopter)
}

/// The vendored directory the adopter declares, relative to its root.
fn vendored(adopter: &Path) -> String {
    let text = std::fs::read_to_string(adopter.join(config::FILE)).unwrap();
    config::read(&text).unwrap().adopt.unwrap().path
}

/// Replace the scripted rule: R1 becomes review-only and R2 becomes the
/// scripted rule, with `SHA256SUMS` refreshed so `check.sh` still passes its
/// integrity stage and runs clean. This is the vendored half of a complete
/// generation switch; the stamp must refuse it, not the integrity stage.
fn switch_scripted_rule(temp: &TempRoot, root: &Path, path: &str) {
    let standards = root.join(path);
    let relative = "STD-02-todo-comments/rules.toml";
    let rules = standards.join(relative);
    let text = std::fs::read_to_string(&rules).unwrap();
    let text = text
        .replace(
            "check = \"portable\"\nscript = \"checks/todo-item.sh\"\n",
            "check = \"review\"\n",
        )
        .replace(
            "[R2]\nstate = \"live\"\ncluster = \"Form\"\nadded = { version = 1, date = \"2026-02-15\" }\norigin = \"seeded\"\nrefs = [\"other-canon@4f2a9c1\"]\ncheck = \"review\"\n",
            "[R2]\nstate = \"live\"\ncluster = \"Form\"\nadded = { version = 1, date = \"2026-02-15\" }\norigin = \"seeded\"\nrefs = [\"other-canon@4f2a9c1\"]\ncheck = \"portable\"\nscript = \"checks/todo-item.sh\"\n",
        );
    assert!(text.contains("check = \"portable\""), "R2 is scripted now");
    std::fs::write(&rules, &text).unwrap();

    let digest = checksum(temp, &standards, relative);
    let sums_path = standards.join("SHA256SUMS");
    let sums = std::fs::read_to_string(&sums_path).unwrap();
    let mut replaced = false;
    let updated: Vec<String> = sums
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            let _old = fields.next();
            let listed = fields.next().unwrap_or_default();
            if listed == relative {
                replaced = true;
                format!("{digest}  {listed}")
            } else {
                line.to_owned()
            }
        })
        .collect();
    assert!(replaced, "{relative} is listed in SHA256SUMS");
    std::fs::write(&sums_path, format!("{}\n", updated.join("\n"))).unwrap();
}

/// The SHA-256 digest of `relative` under `standards`, via the host tool.
fn checksum(temp: &TempRoot, standards: &Path, relative: &str) -> String {
    for (program, args) in [
        ("sha256sum", vec![relative]),
        ("shasum", vec!["-a", "256", relative]),
    ] {
        let mut command = temp.command(program);
        command.args(&args).current_dir(standards);
        let Ok(ran) = cw_supervise::Run::new(command, std::time::Duration::from_secs(60)).run()
        else {
            continue;
        };
        if matches!(ran.end, cw_supervise::End::Exited(status) if status.success()) {
            return String::from_utf8_lossy(&ran.stdout.bytes)
                .split_whitespace()
                .next()
                .expect("a checksum digest")
                .to_owned();
        }
    }
    panic!("the host has neither sha256sum nor shasum");
}

#[test]
fn by_rule_refuses_a_generation_switched_between_the_rule_read_and_the_scan() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let path = vendored(&adopter);

    // The baseline stamp is taken after the rule list is read and before the
    // scan runs: switch the whole scripted generation there.
    let switched = Rc::new(Cell::new(false));
    let _clear = ClearAfterStamp;
    install_after_stamp({
        let switched = Rc::clone(&switched);
        let path = path.clone();
        move |root, paths| {
            if paths == ["canon.baseline"] && !switched.get() {
                switched.set(true);
                switch_scripted_rule(&temp, root, &path);
            }
        }
    });

    let result = check::exec(
        &runtime,
        &Origin::new(Surface::CLI, None),
        Command::ByRule {
            root: adopter.clone(),
            standards: Vec::new(),
        },
    )
    .into_parts()
    .0;

    assert!(switched.get(), "the probe switched the generation");
    let error = result.expect_err("a switched generation is refused, not reported stale");
    assert_eq!(error.code(), "concurrent_edit", "{error}");
    assert_eq!(error.kind(), Kind::Busy, "{error}");
}

#[test]
fn by_rule_refuses_a_declaration_changed_after_its_initial_stamp() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let old_path = vendored(&adopter);
    let new_path = "other/standards";
    copy(&adopter.join(&old_path), &adopter.join(new_path));

    let changed = Rc::new(Cell::new(false));
    let _clear = ClearAfterStamp;
    install_after_stamp({
        let changed = Rc::clone(&changed);
        move |root, paths| {
            if paths == [config::FILE] && !changed.get() {
                changed.set(true);
                let file = root.join(config::FILE);
                let text = std::fs::read_to_string(&file).unwrap();
                std::fs::write(
                    file,
                    text.replace("[adopt]", "[adopt]\npath = \"other/standards\""),
                )
                .unwrap();
            }
        }
    });

    let result = check::exec(
        &runtime,
        &Origin::new(Surface::CLI, None),
        Command::ByRule {
            root: adopter,
            standards: Vec::new(),
        },
    )
    .into_parts()
    .0;

    assert!(changed.get(), "the declaration stamp probe ran");
    let error = result.expect_err("a declaration changed after its stamp is refused");
    assert_eq!(error.code(), "concurrent_edit", "{error}");
    assert_eq!(error.kind(), Kind::Busy, "{error}");
}

#[test]
fn by_rule_refuses_a_path_switch_before_generation_and_a_later_vendor_switch() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let old_path = vendored(&adopter);
    let new_path = "other/standards";
    copy(&adopter.join(&old_path), &adopter.join(new_path));
    let stamps = Rc::new(Cell::new(0));
    let switched = Rc::new(Cell::new(false));
    let _clear = ClearAfterStamp;
    install_after_stamp({
        let stamps = Rc::clone(&stamps);
        let switched = Rc::clone(&switched);
        move |root, paths| {
            if paths == [config::FILE] {
                stamps.set(stamps.get() + 1);
                if stamps.get() == 2 {
                    let file = root.join(config::FILE);
                    let text = std::fs::read_to_string(&file).unwrap();
                    std::fs::write(
                        file,
                        text.replace("[adopt]", "[adopt]\npath = \"other/standards\""),
                    )
                    .unwrap();
                }
            } else if paths == ["canon.baseline"] && !switched.get() {
                switched.set(true);
                switch_scripted_rule(&temp, root, new_path);
            }
        }
    });
    let result = check::exec(
        &runtime,
        &Origin::new(Surface::CLI, None),
        Command::ByRule {
            root: adopter,
            standards: Vec::new(),
        },
    )
    .into_parts()
    .0;
    assert!(stamps.get() >= 2, "the declaration-to-generation probe ran");
    assert!(
        switched.get(),
        "the new vendor generation switched before execute"
    );
    let error = result.expect_err("a switched declaration is refused, not reported stale");
    assert_eq!(error.code(), "concurrent_edit", "{error}");
    assert_eq!(error.kind(), Kind::Busy, "{error}");
}

#[test]
fn by_rule_reports_the_new_generation_after_a_completed_switch() {
    let temp = TempRoot::new("CANON").unwrap();
    let (runtime, adopter) = synced_adopter(&temp);
    let path = vendored(&adopter);
    switch_scripted_rule(&temp, &adopter, &path);

    // The integrity stage would refuse the edited copy, so this case only
    // proves the tally reads the switched list when no race is claimed; the
    // script still runs its one script and finds nothing.
    let result = check::exec(
        &runtime,
        &Origin::new(Surface::CLI, None),
        Command::ByRule {
            root: adopter,
            standards: Vec::new(),
        },
    )
    .into_parts()
    .0;

    // SHA256SUMS was refreshed, so the run is accepted; rows come from the
    // switched list (R2), not the original one (R1).
    let outcome = result.unwrap();
    let Outcome::ByRule(report) = outcome else {
        panic!("not a by-rule outcome: {outcome:?}");
    };
    assert_eq!(report.rules.len(), 1, "{report:?}");
    assert_eq!(report.rules[0].standard, "STD-02");
    assert_eq!(report.rules[0].number, 2);
    assert_eq!(report.rules[0].findings, 0);
}
