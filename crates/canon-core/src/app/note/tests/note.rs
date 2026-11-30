/// Files the tests inspect after a command, outside the code under test.
/// Only this module is exempt from the file bans in `clippy.toml`.
mod fixture {
    #![expect(
        clippy::disallowed_methods,
        reason = "fixture files beside the code under test; only this module is exempt"
    )]

    use std::path::Path;

    /// The text of the file `path`.
    pub(super) fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    /// Put a directory where the file `path` is, so an append to it fails.
    pub(super) fn replace_with_dir(path: &Path) {
        std::fs::remove_file(path).unwrap();
        std::fs::create_dir(path).unwrap();
    }
}

use crate::app::note::{Command, NewNote};
use canon_store::contract::Priority;
use time::OffsetDateTime;

fn new_note(title: &str) -> NewNote {
    NewNote {
        title: title.parse().unwrap(),
        body: None,
        tags: Vec::new(),
        priority: Priority::Normal,
    }
}

#[test]
fn lock_timeout_audited_command_waits_for_its_deadline_and_records_one_failure_line() {
    use crate::app::note::exec;
    use crate::composition::{Runtime, State};
    use canon_store::Store;
    use cw_app::{Origin, Surface};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    // The kit's private (0700) temp root, as a store directory must be.
    let dir = cw_testkit::TempRoot::new("CANON").unwrap();

    // Another writer holds a write transaction for the duration of the
    // command, as another process would.
    let (taken_tx, taken_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel::<()>(1);
    let holder = Store::open(dir.path());
    let held = std::thread::spawn(move || {
        holder
            .write(|_tx| {
                taken_tx.send(()).unwrap();
                let _ = release_rx.recv_timeout(Duration::from_secs(30));
                Ok(())
            })
            .unwrap();
    });
    taken_rx.recv_timeout(Duration::from_secs(30)).unwrap();

    let deadline = Duration::from_millis(80);
    let runtime = Runtime::new(
        dir.path(),
        State::new(Store::open(dir.path()).with_lock_wait(deadline)),
    )
    .with_clock(cw_base::Clock::fixed(OffsetDateTime::UNIX_EPOCH));
    let origin = Origin::new(Surface::CLI, Some("alice".to_owned()));
    let audit_path = runtime.audit_log().path();

    let started = Instant::now();
    let finished = exec(&runtime, &origin, Command::Add(new_note("blocked")));
    let elapsed = started.elapsed();
    let err_code = finished.result().unwrap_err().code();
    // The surface renders before it settles: only the started line exists.
    let lines_before_settle = fixture::read(&audit_path).lines().count();
    let (_result, warning) = finished.settle();
    drop(release_tx);
    let join_deadline = Instant::now() + Duration::from_secs(30);
    while !held.is_finished() {
        assert!(Instant::now() < join_deadline, "holder thread timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
    held.join().unwrap();

    assert_eq!(err_code, "store_locked");
    assert!(warning.is_none(), "unexpected audit warning: {warning:?}");
    assert_eq!(
        lines_before_settle, 1,
        "only the started line is written before settle"
    );
    // A lower bound only: how long a loaded host takes past the deadline is not
    // part of the behaviour under test.
    assert!(
        elapsed >= deadline,
        "expected at least one deadline ({deadline:?}), took {elapsed:?}"
    );

    let audit_raw = fixture::read(&audit_path);
    let lines: Vec<serde_json::Value> = audit_raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines.len(),
        2,
        "expected a started and an outcome line, got {lines:?}"
    );
    assert_eq!(lines[0]["phase"], "started");
    assert_eq!(lines[1]["phase"], "outcome");
    assert_eq!(lines[1]["id"], lines[0]["id"]);
    assert_eq!(lines[1]["command"], "note add");
    assert_eq!(lines[1]["status"], "failure");
    assert_eq!(lines[1]["error_code"], "store_locked");
    assert_eq!(lines[1]["self_reported_actor"], "alice");
    assert_eq!(lines[1]["surface"], "cli");
    assert_eq!(lines[1]["at"], "1970-01-01T00:00:00Z");
}

#[test]
fn an_outcome_line_that_cannot_be_written_is_a_warning_and_the_write_stands() {
    // The outcome line is written after the command ran: a failure there
    // fails open (STD-02 R31), returned as a warning for the surface.
    use crate::app::note::exec;
    use crate::composition::{Runtime, State};
    use canon_store::Store;
    use cw_app::{Origin, Surface};

    let dir = cw_testkit::TempRoot::new("CANON").unwrap();
    let runtime = Runtime::new(dir.path(), State::new(Store::open(dir.path())));
    let origin = Origin::new(Surface::CLI, None);
    let audit_path = runtime.audit_log().path();
    let finished = exec(&runtime, &origin, Command::Add(new_note("stands")));
    assert!(finished.result().is_ok());
    fixture::replace_with_dir(&audit_path);
    let (result, warning) = finished.settle();
    assert!(result.is_ok());
    let warning = warning
        .expect("the failed outcome line is a warning")
        .to_string();
    assert!(warning.contains("note add"), "{warning}");
    let listed = exec(&runtime, &origin, Command::List(Default::default()));
    let (listed, _) = listed.settle();
    assert!(format!("{listed:?}").contains("stands"), "{listed:?}");
}
