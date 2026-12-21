//! Deterministic declaration replacement during inbox amend.
//!
//! STD-04 R23: a declaration swapped mid-write needs an in-process hook unavailable via CLI.
#![expect(
    clippy::disallowed_methods,
    reason = "test constructs a private checkout"
)]

use canon_store::contract::Kind;

use super::resolve::{CHANGE, file, fixture};
use crate::app::amend::Input;
use crate::app::inbox::{self, Command};

#[test]
fn changed_declaration_is_refused_before_writing() {
    for initially_missing in [false, true] {
        let (temp, runtime, origin) = fixture();
        let id = file(&runtime, &origin, Kind::Gap);
        let draft = Command::Draft {
            id: id.clone(),
            input: Input::Json(CHANGE.as_bytes().to_vec()),
        };
        inbox::exec(&runtime, &origin, draft)
            .into_parts()
            .0
            .unwrap();
        let dir = temp.path().join("canon");
        copy(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/canon")),
            &dir,
        );
        for args in [
            &["init", "-q"][..],
            &["add", "-A"],
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ],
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
        let config = dir.join("canon.toml");
        if !initially_missing {
            std::fs::write(
                &config,
                "[canon]\nformat = 1\nname = \"house\"\npath = \"standards\"\n",
            )
            .unwrap();
        }
        if initially_missing {
            std::fs::remove_file(&config).unwrap();
        }
        let replacement = "[canon]\nformat = 1\nname = \"other\"\npath = \"standards\"\n";
        let target = config.clone();
        crate::app::inbox::write::set_test_hook(move || {
            std::fs::write(target, replacement).unwrap()
        });
        let command = Command::Write {
            id,
            dir: dir.clone(),
        };
        let result = inbox::exec(&runtime, &origin, command).into_parts().0;
        assert_eq!(result.unwrap_err().code(), "item_other_canon");
        assert_eq!(std::fs::read_to_string(config).unwrap(), replacement);
        let status = temp
            .command("git")
            .arg("-C")
            .arg(&dir)
            .args(["status", "--porcelain"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(status.stdout).unwrap().trim(),
            "M canon.toml"
        );
    }
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(path, target).unwrap();
        }
    }
}
