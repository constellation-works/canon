//! Two cooperating declaration writers at the compare-to-rename boundary.
//!
//! STD-04 R23: the compare-to-rename race needs an in-process hook unavailable via CLI.
#![expect(
    clippy::disallowed_methods,
    reason = "the test sets up the declaration and checks its resulting bytes"
)]

use canon_store::Store;
use cw_testkit::TempRoot;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crate::app::adopt::{self, Change, Command, Outcome};
use crate::worktree::install_after_compare;
use crate::{Error, Origin, Runtime, State, Surface};

const BEFORE: &str = "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = []\n";

const WINNER: &str =
    "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\"]\n";

const BOTH: &str =
    "[adopt]\ncanon = \"https://example.invalid/canon\"\nstandards = [\"STD-01\", \"STD-02\"]\n";

fn add(data: &Path, repo: PathBuf, id: &str) -> Result<Outcome, Error> {
    let runtime = Runtime::new(data, State::new(Store::open(data)));
    let origin = Origin::new(Surface::CLI, None);
    let command = Command::Declare {
        root: repo,
        change: Change::Add,
        ids: vec![id.to_owned()],
        canon: None,
    };
    adopt::exec(&runtime, &origin, command).into_parts().0
}

#[test]
fn a_second_adopt_cannot_write_between_the_first_comparison_and_rename() {
    let temp = TempRoot::new("CANON").unwrap();
    let repo = temp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let declaration = repo.join("canon.toml");
    std::fs::write(&declaration, BEFORE).unwrap();

    let peer_data = temp.path().join("peer-data");
    let peer_repo = repo.join(".");
    // The peer sends one result, so capacity 1 never blocks it.
    let (send, receive) = mpsc::sync_channel(1);
    let (data, root) = (peer_data.clone(), peer_repo.clone());
    // Let the peer finish before the first writer can rename its staged file.
    install_after_compare(move || {
        let result = std::thread::spawn(move || add(&data, root, "STD-02"))
            .join()
            .unwrap();
        send.send(result).unwrap();
    });

    add(&temp.path().join("data"), repo, "STD-01").unwrap();

    let peer = receive.try_recv().unwrap();
    assert_eq!(std::fs::read_to_string(&declaration).unwrap(), WINNER);
    let error = peer.expect_err("a successful peer write would have been overwritten");
    assert_eq!(error.code(), "concurrent_edit");
    assert_eq!(error.kind(), crate::Kind::Busy);

    add(&peer_data, peer_repo, "STD-02").unwrap();
    assert_eq!(std::fs::read_to_string(declaration).unwrap(), BOTH);
}
