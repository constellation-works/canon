//! The declaration appearing at sync startup cannot bypass its lock.
//!
//! STD-04 R23: a declaration appearing at sync startup needs an in-process race hook.
#![expect(
    clippy::disallowed_methods,
    reason = "the test creates an isolated repository"
)]

use canon_store::Store;
use cw_testkit::TempRoot;

use crate::app::{adopt, sync};
use crate::{Origin, Runtime, State, Surface};

#[test]
fn declaration_created_after_absent_observation_is_not_vendored_unlocked() {
    let temp = TempRoot::new("CANON").unwrap();
    let root = temp.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    let peer_root = root.clone();
    let peer_data = temp.path().join("peer-data");
    sync::vendor::install_after_observation(move || {
        std::thread::spawn(move || {
            let runtime = Runtime::new(&peer_data, State::new(Store::open(&peer_data)));
            let origin = Origin::new(Surface::CLI, None);
            let command = adopt::Command::Declare {
                root: peer_root,
                change: adopt::Change::Add,
                ids: vec!["STD-01".to_owned()],
                // A local path, which adopt declares without reading it.
                canon: Some("../canon".to_owned()),
            };
            adopt::exec(&runtime, &origin, command)
                .into_parts()
                .0
                .unwrap();
        })
        .join()
        .unwrap();
    });
    let data = temp.path().join("data");
    let runtime = Runtime::new(&data, State::new(Store::open(&data)));
    let origin = Origin::new(Surface::CLI, None);
    let command = sync::Command::Vendor {
        root: root.clone(),
        to: None,
        canon: None,
        mirrors: None,
        effect: sync::Effect::Write,
    };
    let error = sync::exec(&runtime, &origin, command)
        .into_parts()
        .0
        .unwrap_err();
    assert_eq!(error.code(), "adopt_not_declared");
    assert!(root.join("canon.toml").exists());
    assert!(!root.join("docs").exists());
}
