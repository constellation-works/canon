//! Integration coverage for the dependency-direction script's subdomain import checks (STD-02 R61).
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files and runs the copied gate script; production code may not"
)]

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use support::CommandDeadline;
use support::script::{copy_script, isolated_path};

const APPS: &[&str] = &[
    "adopt",
    "amend",
    "baseline",
    "certify",
    "check",
    "due",
    "fetch",
    "foresight",
    "health",
    "inbox",
    "init",
    "lint",
    "resolve",
    "setup",
    "status",
    "sync",
    "upkeep",
];

const FORMAT_SUBDOMAINS: &[&str] = &["foresight", "lint", "vendor"];

/// Minimal three-crate workspace with every declared `app/` and `format/` subdomain
/// and the copied dependency-direction and module-cycle scripts.
fn dependency_fixture(root: &Path) -> PathBuf {
    let script = copy_script("check-dependency-direction.sh", root);
    copy_script("check-module-cycles.sh", root);

    let files = [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/canon-store\", \"crates/canon-core\", \"crates/canon\"]\nresolver = \"2\"\n",
        ),
        (
            "crates/canon-store/Cargo.toml",
            "[package]\nname = \"canon-store\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("crates/canon-store/src/lib.rs", "//! Store.\n"),
        (
            "crates/canon-store/src/driver/sqlite/schema/mod.rs",
            "//! Schema.\n",
        ),
        (
            "crates/canon-core/Cargo.toml",
            "[package]\nname = \"canon-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ncanon-store = { path = \"../canon-store\" }\n",
        ),
        (
            "crates/canon-core/src/lib.rs",
            "//! Core.\npub mod app;\npub mod format;\n",
        ),
        ("crates/canon-core/src/app/mod.rs", "//! Apps.\n"),
        ("crates/canon-core/src/format/mod.rs", "//! Format.\n"),
        (
            "crates/canon-core/src/format/date.rs",
            "//! Leaf date parser.\n",
        ),
        (
            "crates/canon/Cargo.toml",
            "[package]\nname = \"canon\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ncanon-core = { path = \"../canon-core\" }\n",
        ),
        ("crates/canon/src/main.rs", "//! Binary.\nfn main() {}\n"),
    ];
    for (path, text) in files {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }
    for app in APPS {
        let path = root.join(format!("crates/canon-core/src/app/{app}/mod.rs"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            "//! App stub.\npub fn exec() { cw_app::exec::<Stub>(); }\n",
        )
        .unwrap();
    }
    for subdomain in FORMAT_SUBDOMAINS {
        let path = root.join(format!("crates/canon-core/src/format/{subdomain}/mod.rs"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "//! Format subdomain stub.\n").unwrap();
    }
    script
}

fn run_dependency_direction(temp: &cw_testkit::TempRoot, script: &Path) -> (Option<i32>, String) {
    let path = isolated_path(temp);
    let out = temp
        .command(script)
        .env("PATH", &path)
        .output_with_deadline()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn check_dependency_direction_passes_on_declared_app_and_format_edges() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);

    // Allowed direct `use`, grouped `use`, qualified path, re-export, inline `mod`,
    // and comments/string literals mentioning undeclared siblings.
    fs::write(
        root.join("crates/canon-core/src/app/baseline/write.rs"),
        "use crate::app::check::scan;\nuse super::super::fetch::read;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/check/run.rs"),
        "use crate::app::{fetch, resolve, sync};\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/certify/write.rs"),
        "fn run(_: crate::app::resolve::RuleSets) { let _ = super::super::fetch::read(); }\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/upkeep/mod.rs"),
        "//! Upkeep.\npub(crate) use crate::app::amend::apply;\nuse super::{inbox, status};\npub fn exec() { cw_app::exec::<Stub>(); }\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/sync/mod.rs"),
        "//! Sync.\nmod inner { use super::super::fetch::read; }\npub fn exec() { cw_app::exec::<Stub>(); }\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/adopt/mod.rs"),
        "//! Adopt mentions crate::app::fetch in a doc comment.\nconst NOTE: &str = \"crate::app::sync\";\npub fn exec() { cw_app::exec::<Stub>(); }\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/format/foresight/mod.rs"),
        "use super::lint::Problem;\nuse super::date::is_date;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/format/vendor/check.rs"),
        "use crate::format::lint::adopter;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/format/date.rs"),
        "// Mentions super::lint::Problem only in a comment.\nconst RAW: &str = r#\"crate::format::vendor::Lock\"#;\n",
    )
    .unwrap();

    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn check_dependency_direction_refuses_undeclared_imports_in_every_form() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);

    // 1. Plain `use` (crate:: and super::)
    fs::write(
        root.join("crates/canon-core/src/app/adopt/declare.rs"),
        "use crate::app::status::Command;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/amend/edit.rs"),
        "use super::super::lint::Report;\n",
    )
    .unwrap();

    // 2. Grouped and nested `use` (including transitive reach: baseline -> check -> sync)
    fs::write(
        root.join("crates/canon-core/src/app/baseline/write.rs"),
        "use crate::app::{check, sync};\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/init/create.rs"),
        "use crate::{\n    app::{fetch::Command, lint},\n};\n",
    )
    .unwrap();

    // 3. Qualified paths (type in signature, and multiline expression)
    fs::write(
        root.join("crates/canon-core/src/app/due/read.rs"),
        "fn sneak(_: crate::app::fetch::Command) {}\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/lint/canon.rs"),
        "fn sneak() {\n    let _ = crate::app\n        ::status::read();\n}\n",
    )
    .unwrap();

    // 4. Aliases (direct alias and parent-module alias)
    fs::write(
        root.join("crates/canon-core/src/app/foresight/list.rs"),
        "use crate::app::fetch as f;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/setup/flow.rs"),
        "use crate::app as apps;\nfn sneak() { let _ = apps::sync::vendor(); }\n",
    )
    .unwrap();

    // 5. Re-export (`pub(crate) use` / `pub use`)
    fs::write(
        root.join("crates/canon-core/src/app/fetch/mod.rs"),
        "//! Fetch.\npub(crate) use crate::app::sync::Outcome;\npub fn exec() { cw_app::exec::<Stub>(); }\n",
    )
    .unwrap();

    // 6. Format subdomains and flat format parser file
    fs::write(
        root.join("crates/canon-core/src/format/lint/mod.rs"),
        "use super::vendor::Lock;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/format/foresight/mod.rs"),
        "pub use crate::format::vendor::Report;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/format/date.rs"),
        "use super::lint::Problem;\n",
    )
    .unwrap();

    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(1), "{stderr}");
    for expected in [
        "crates/canon-core/src/app/adopt/declare.rs:1: `app/adopt` imports undeclared sibling `app::status`",
        "crates/canon-core/src/app/amend/edit.rs:1: `app/amend` imports undeclared sibling `app::lint`",
        "crates/canon-core/src/app/baseline/write.rs:1: `app/baseline` imports undeclared sibling `app::sync`",
        "crates/canon-core/src/app/init/create.rs:2: `app/init` imports undeclared sibling `app::fetch`",
        "crates/canon-core/src/app/init/create.rs:2: `app/init` imports undeclared sibling `app::lint`",
        "crates/canon-core/src/app/due/read.rs:1: `app/due` references undeclared sibling `app::fetch`",
        "crates/canon-core/src/app/lint/canon.rs:2: `app/lint` references undeclared sibling `app::status`",
        "crates/canon-core/src/app/foresight/list.rs:1: `app/foresight` imports undeclared sibling `app::fetch`",
        "crates/canon-core/src/app/setup/flow.rs:2: `app/setup` references undeclared sibling `app::sync`",
        "crates/canon-core/src/app/fetch/mod.rs:2: `app/fetch` imports undeclared sibling `app::sync`",
        "crates/canon-core/src/format/lint/mod.rs:1: `format/lint` imports undeclared sibling `format::vendor`",
        "crates/canon-core/src/format/foresight/mod.rs:1: `format/foresight` imports undeclared sibling `format::vendor`",
        "crates/canon-core/src/format/date.rs:1: `format/date` imports undeclared sibling `format::lint`",
    ] {
        assert!(
            stderr.contains(expected),
            "{expected}\nactual stderr:\n{stderr}"
        );
    }
}

#[test]
fn check_dependency_direction_refuses_wildcard_import_unlisted_and_stale_subdomains() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);

    // Wildcard import of parent `app` module.
    fs::write(
        root.join("crates/canon-core/src/app/adopt/declare.rs"),
        "use crate::app::*;\n",
    )
    .unwrap();
    // Unlisted new app directory.
    fs::create_dir_all(root.join("crates/canon-core/src/app/extra")).unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/extra/mod.rs"),
        "//! Extra.\npub fn exec() { cw_app::exec::<Stub>(); }\n",
    )
    .unwrap();
    // Stale declared app removed from disk.
    fs::remove_dir_all(root.join("crates/canon-core/src/app/foresight")).unwrap();

    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(1), "{stderr}");
    for expected in [
        "crates/canon-core/src/app/adopt/declare.rs:1: `app/adopt` uses wildcard import of `app`",
        "app/extra: subdomain has no declared sibling-import row (STD-02 R61)",
        "app/foresight: declared in sibling-import allowlist, but directory does not exist",
    ] {
        assert!(
            stderr.contains(expected),
            "{expected}\nactual stderr:\n{stderr}"
        );
    }
}

#[test]
fn check_dependency_direction_refuses_cyclic_declared_allowlist() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);

    let text = fs::read_to_string(&script).unwrap();
    let cyclic = text.replacen(
        "adopt: fetch sync\namend:\n",
        "adopt: amend\namend: adopt\n",
        1,
    );
    assert_ne!(text, cyclic, "fixture script did not match expected rows");
    fs::write(&script, cyclic).unwrap();

    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("app: declared sibling-import cycle: adopt -> amend -> adopt"),
        "{stderr}"
    );
}

#[test]
fn check_dependency_direction_refuses_an_undeclared_import_for_every_row() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);

    // Every app row gets one undeclared sibling import (outside its declared set).
    let forbidden_apps = [
        ("adopt", "status"),
        ("amend", "fetch"),
        ("baseline", "sync"),
        ("certify", "sync"),
        ("check", "status"),
        ("due", "fetch"),
        ("fetch", "sync"),
        ("foresight", "lint"),
        ("health", "amend"),
        ("inbox", "status"),
        ("init", "fetch"),
        ("lint", "status"),
        ("resolve", "sync"),
        ("setup", "fetch"),
        ("status", "fetch"),
        ("sync", "resolve"),
        ("upkeep", "fetch"),
    ];
    assert_eq!(forbidden_apps.len(), APPS.len());
    for (app, forbidden) in forbidden_apps {
        fs::write(
            root.join(format!("crates/canon-core/src/app/{app}/probe.rs")),
            format!("use crate::app::{forbidden}::Command;\n"),
        )
        .unwrap();
    }

    // Every format subdomain row gets one undeclared sibling subdomain import.
    let forbidden_format = [
        ("foresight", "vendor"),
        ("lint", "foresight"),
        ("vendor", "foresight"),
    ];
    assert_eq!(forbidden_format.len(), FORMAT_SUBDOMAINS.len());
    for (subdomain, forbidden) in forbidden_format {
        fs::write(
            root.join(format!("crates/canon-core/src/format/{subdomain}/probe.rs")),
            format!("use crate::format::{forbidden}::Item;\n"),
        )
        .unwrap();
    }

    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(1), "{stderr}");
    for (app, forbidden) in forbidden_apps {
        let expected = format!(
            "crates/canon-core/src/app/{app}/probe.rs:1: `app/{app}` imports undeclared sibling `app::{forbidden}`"
        );
        assert!(
            stderr.contains(&expected),
            "{expected}\nactual stderr:\n{stderr}"
        );
    }
    for (subdomain, forbidden) in forbidden_format {
        let expected = format!(
            "crates/canon-core/src/format/{subdomain}/probe.rs:1: `format/{subdomain}` imports undeclared sibling `format::{forbidden}`"
        );
        assert!(
            stderr.contains(&expected),
            "{expected}\nactual stderr:\n{stderr}"
        );
    }
}
