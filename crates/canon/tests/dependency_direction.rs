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
    "adopt", "amend", "baseline", "check", "fetch", "inbox", "init", "lint", "resolve", "setup",
    "status", "sync",
];

const FORMAT_SUBDOMAINS: &[&str] = &["lint", "vendor"];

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
        root.join("crates/canon-core/src/app/status/mod.rs"),
        "//! Status.\npub(crate) use crate::app::inbox::unresolved;\nuse super::{lint, sync};\npub fn exec() { cw_app::exec::<Stub>(); }\n",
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
        root.join("crates/canon-core/src/format/vendor/mod.rs"),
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

    // One alias, two blocks: only the first names `app`, so only its edge counts.
    // The nested block inherits it, and the inner rebinding hides it.
    fs::write(
        root.join("crates/canon-core/src/app/check/block.rs"),
        "fn one() { use crate::app as m; { m::fetch::read(); } }\nfn two() { use other as m; m::status::read(); }\nfn three() { use crate::app as m; { use other as m; m::status::read(); } }\n",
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
        root.join("crates/canon-core/src/app/resolve/read.rs"),
        "fn sneak(_: crate::app::sync::Command) {}\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/lint/canon.rs"),
        "fn sneak() {\n    let _ = crate::app\n        ::status::read();\n}\n",
    )
    .unwrap();

    // 4. Aliases (direct alias and parent-module alias)
    fs::write(
        root.join("crates/canon-core/src/app/inbox/list.rs"),
        "use crate::app::fetch as f;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/canon-core/src/app/setup/flow.rs"),
        "use crate::app as apps;\nfn sneak() { let _ = apps::sync::vendor(); }\n",
    )
    .unwrap();

    // One alias reused across blocks, inherited by a nested one, bound twice in
    // one scope, and chained through another alias.
    fs::write(
        root.join("crates/canon-core/src/app/setup/block.rs"),
        "fn one() { use crate as m; m::app::sync::read(); }\nfn two() { use crate::app as m; { m::fetch::read(); } }\n#[cfg(unix)] use crate as c;\n#[cfg(windows)] use crate::app as c;\nfn three() { c::app::lint::read(); }\nfn four() { c::status::read(); }\nfn five() { use crate as r; use r::app as a; a::inbox::read(); }\n",
    )
    .unwrap();
    // A semicolon inside an unclosed group ends that statement only.
    fs::write(
        root.join("crates/canon-core/src/app/setup/semicolon.rs"),
        "use crate::app::{sync;\nuse crate::app::lint::Report;\n",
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
        root.join("crates/canon-core/src/format/lint/report.rs"),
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
        "crates/canon-core/src/app/resolve/read.rs:1: `app/resolve` references undeclared sibling `app::sync`",
        "crates/canon-core/src/app/lint/canon.rs:2: `app/lint` references undeclared sibling `app::status`",
        "crates/canon-core/src/app/inbox/list.rs:1: `app/inbox` imports undeclared sibling `app::fetch`",
        "crates/canon-core/src/app/setup/flow.rs:2: `app/setup` references undeclared sibling `app::sync`",
        "crates/canon-core/src/app/setup/block.rs:1: `app/setup` references undeclared sibling `app::sync`",
        "crates/canon-core/src/app/setup/block.rs:2: `app/setup` references undeclared sibling `app::fetch`",
        "crates/canon-core/src/app/setup/block.rs:5: `app/setup` references undeclared sibling `app::lint`",
        "crates/canon-core/src/app/setup/block.rs:6: `app/setup` references undeclared sibling `app::status`",
        "crates/canon-core/src/app/setup/block.rs:7: `app/setup` references undeclared sibling `app::inbox`",
        "crates/canon-core/src/app/setup/semicolon.rs:1: `app/setup` imports undeclared sibling `app::sync`",
        "crates/canon-core/src/app/setup/semicolon.rs:2: `app/setup` imports undeclared sibling `app::lint`",
        "crates/canon-core/src/app/fetch/mod.rs:2: `app/fetch` imports undeclared sibling `app::sync`",
        "crates/canon-core/src/format/lint/mod.rs:1: `format/lint` imports undeclared sibling `format::vendor`",
        "crates/canon-core/src/format/lint/report.rs:1: `format/lint` imports undeclared sibling `format::vendor`",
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
    fs::remove_dir_all(root.join("crates/canon-core/src/app/setup")).unwrap();

    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(1), "{stderr}");
    for expected in [
        "crates/canon-core/src/app/adopt/declare.rs:1: `app/adopt` uses wildcard import of `app`",
        "app/extra: subdomain has no declared sibling-import row (STD-02 R61)",
        "app/setup: declared in sibling-import allowlist, but directory does not exist",
    ] {
        assert!(
            stderr.contains(expected),
            "{expected}\nactual stderr:\n{stderr}"
        );
    }
}

/// The core may depend on the kit's `cw-fs`, for its worktree module alone.
#[test]
fn check_dependency_direction_allows_cw_fs_in_the_worktree_module_alone() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);
    let core = root.join("crates/canon-core");
    // The check reads manifests alone, so the version is never resolved.
    let manifest = fs::read_to_string(core.join("Cargo.toml")).unwrap();
    fs::write(
        core.join("Cargo.toml"),
        format!("{manifest}cw-fs = \"0.1\"\n"),
    )
    .unwrap();
    fs::create_dir_all(core.join("src/worktree")).unwrap();
    fs::write(
        core.join("src/worktree/mod.rs"),
        "//! Worktree.\nfn publish() { cw_fs::rename_new(); }\n",
    )
    .unwrap();
    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(0), "{stderr}");

    for (file, line) in [
        ("src/lib.rs", "use cw_fs as files;"),
        (
            "src/app/init/create.rs",
            "fn sneak() { cw_fs::rename_new(); }",
        ),
        ("src/format/date.rs", "use cw_fs::rename_new;"),
    ] {
        let path = core.join(file);
        let before = fs::read_to_string(&path).ok();
        let text = before.clone().unwrap_or_else(|| "//! New.\n".to_owned());
        fs::write(&path, format!("{text}{line}\n")).unwrap();
        let (code, stderr) = run_dependency_direction(&temp, &script);
        assert_eq!(code, Some(1), "{file}: {stderr}");
        assert!(
            stderr.contains(line) && stderr.contains("cw_fs belongs in canon-core/src/worktree/"),
            "{file}: {stderr}"
        );
        match before {
            Some(before) => fs::write(&path, before).unwrap(),
            None => fs::remove_file(&path).unwrap(),
        }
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
        ("check", "status"),
        ("fetch", "sync"),
        ("inbox", "status"),
        ("init", "fetch"),
        ("lint", "status"),
        ("resolve", "sync"),
        ("setup", "fetch"),
        ("status", "fetch"),
        ("sync", "resolve"),
    ];
    assert_eq!(forbidden_apps.len(), APPS.len());
    for (app, forbidden) in forbidden_apps {
        fs::write(
            root.join(format!("crates/canon-core/src/app/{app}/probe.rs")),
            format!("use crate::app::{forbidden}::Command;\n"),
        )
        .unwrap();
    }

    // `vendor` may import `lint`, the only other format subdomain, so `lint`
    // is the one row with an undeclared sibling.
    assert_eq!(FORMAT_SUBDOMAINS, ["lint", "vendor"]);
    let forbidden_format = [("lint", "vendor")];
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

#[test]
fn check_dependency_direction_refuses_script_termination_in_the_check_handler() {
    let temp = cw_testkit::TempRoot::new("CANON").unwrap();
    let root = temp.path();
    let script = dependency_fixture(root);
    let handler = root.join("crates/canon/src/command/check.rs");
    fs::create_dir_all(handler.parent().unwrap()).unwrap();

    // The app's accessor, the raw exit and a comment are the handler's to use.
    fs::write(
        &handler,
        "// Ended::Signaled is the app's.\nfn output(outcome: Outcome) { let _ = (outcome.failure(), ended.code()); }\n",
    )
    .unwrap();
    let (code, stderr) = run_dependency_direction(&temp, &script);
    assert_eq!(code, Some(0), "{stderr}");

    for source in [
        "use canon_core::script::Ended;",
        "use canon_core::{app::check, script::{Ended as End}};",
        "fn why() { match ended { script::Ended::TimedOut => {} } }",
        "fn why() { if let End::Exited(1) = ended {} }",
        "fn why() -> u64 { canon_core::script::DEADLINE.as_secs() }",
    ] {
        fs::write(&handler, format!("//! Check.\n{source}\n")).unwrap();
        let (code, stderr) = run_dependency_direction(&temp, &script);
        assert_eq!(code, Some(1), "{source}: {stderr}");
        for expected in [
            format!("crates/canon/src/command/check.rs:2:{source}"),
            "the check handler takes a script's failure from the check app's Outcome::failure"
                .to_owned(),
        ] {
            assert!(stderr.contains(&expected), "{expected}\n{stderr}");
        }
    }
}
