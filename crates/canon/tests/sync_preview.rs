//! `canon sync --dry-run` through the built binary: it lists each rule a sync
//! brings once, says which need a decision, and names what else comes along;
//! it refuses where a sync refuses before it writes; it writes nothing, runs
//! nothing, and a sync at the same commit then does what it said.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration fixtures read, write and lock their own files"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixture setup must succeed"
)]

mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

use support::{CommandDeadline as _, Fixture, text, tree};

/// The fixture's first standard.
const ONE: &str = "standards/STD-01-commit-messages";

/// The fixture's second standard, with a rust part.
const TWO: &str = "standards/STD-02-todo-comments";

/// The canon's declared URL.
const URL: &str = "https://example.invalid/canon";

/// A deviation from a rule that changes later.
const DEVIATION: &str = "\n[[adopt.deviation]]\nkind = \"waiver\"\nrule = \"STD-02@2 §R1\"\n\
                         scope = \"old notes\"\ndecision = \"docs/decisions.md#todo\"\n";

/// One refusal: a repository, what is done to it, how it is synced, and the
/// code.
struct Case {
    name: &'static str,
    config: String,
    prepare: fn(&Path),
    args: Vec<String>,
    code: &'static str,
}

/// The format 2 fixture canon and one repository that adopts from it.
struct Repos {
    fx: Fixture,
    canon: PathBuf,
    adopter: PathBuf,
}

impl Repos {
    /// `profile` is the record's profile, and `rest` is what follows its
    /// standards.
    fn new(profile: &str, rest: &str) -> Self {
        let fx = Fixture::new();
        let canon = fx.elsewhere("canon");
        support::copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon-two"),
            &canon,
        );
        // It leaves a mark wherever it runs.
        write(
            &canon.join(TWO).join("checks/mark.sh"),
            ": > ran-a-canon-script\n",
        );
        fx.git(&canon, &["init", "-q"]);
        fx.serve(URL, &canon);
        let adopter = fx.elsewhere("repo");
        std::fs::create_dir_all(&adopter).unwrap();
        write(&adopter.join("AGENTS.md"), "# Agents\n");
        let repos = Self { fx, canon, adopter };
        repos.declare(profile, "\"STD-01\", \"STD-02\"", rest);
        repos.commit("the first pin");
        repos
    }

    fn declare(&self, profile: &str, standards: &str, rest: &str) {
        write(
            &self.adopter.join("canon.toml"),
            &format!(
                "[adopt]\nformat = 2\nprofile = {profile}\ncanon = \"{URL}\"\n\
                 standards = [{standards}]\n{rest}"
            ),
        );
    }

    fn commit(&self, message: &str) {
        self.fx.git(&self.canon, &["add", "-A"]);
        self.fx.git(&self.canon, &["commit", "-qm", message]);
    }

    fn run(&self, args: &[&str]) -> Output {
        run(
            &self.fx,
            &self.adopter,
            &[&["sync", "--canon", self.canon.to_str().unwrap()], args].concat(),
        )
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(&[args, &["--json"]].concat());
        assert!(out.status.success(), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

fn run(fx: &Fixture, dir: &Path, args: &[&str]) -> Output {
    fx.cmd(args)
        .current_dir(dir)
        .output_with_deadline()
        .unwrap()
}

fn write(file: &Path, text: &str) {
    std::fs::write(file, text).unwrap();
}

fn edit(file: &Path, from: &str, to: &str) {
    let before = std::fs::read_to_string(file).unwrap();
    assert!(before.contains(from), "{file:?} lacks {from:?}");
    write(file, &before.replacen(from, to, 1));
}

fn append(file: &Path, more: &str) {
    let before = std::fs::read_to_string(file).unwrap();
    write(file, &format!("{before}{more}"));
}

/// A `rules.toml` table for rule `number`, added in `version`.
fn facts(number: u32, version: u32, rest: &str) -> String {
    format!(
        "\n[R{number}]\nstate = \"live\"\ncluster = \"Form\"\n\
         added = {{ version = {version}, date = \"2026-04-01\" }}\norigin = \"unrecorded\"\n{rest}"
    )
}

/// Move the canon on by two versions of STD-02 and one of STD-01.
fn evolve(repos: &Repos) {
    let one = repos.canon.join(ONE);
    let two = repos.canon.join(TWO);
    let rules = two.join("STD-02.md");
    // v3: the scripted R1 changes, and three rules enter.
    edit(&rules, "version: 2", "version: 3");
    edit(&rules, "name a tracked item", "name an open tracked item");
    edit(
        &rules,
        "in one sentence.\n",
        "in one sentence.\n\
         - **R4.** A TODO SHOULD NOT outlive its item, whatever `MUST` says.\n\
         - **R5.** A TODO MUST be in English.\n\
         - **R6.** A repository MUST gate its TODO count.\n",
    );
    edit(
        &two.join("rules.toml"),
        "added = { version = 1, date = \"2026-02-15\" }\n",
        "added = { version = 1, date = \"2026-02-15\" }\n\
         changed = { version = 3, date = \"2026-04-01\" }\n",
    );
    append(
        &two.join("rules.toml"),
        &[
            facts(4, 3, "check = \"review\"\n"),
            facts(5, 3, "check = \"portable\"\nscript = \"checks/new.py\"\n"),
            facts(6, 3, "check = \"local\"\npartial = true\n"),
        ]
        .concat(),
    );
    edit(
        &two.join("CHANGELOG.md"),
        "- v2",
        "- v3 (2026-04-01): more rules.\n  - run the migration before you sync.\n- v2",
    );
    write(
        &two.join("checks/new.py"),
        "open('ran-a-canon-script', 'w')\n",
    );
    std::fs::remove_file(two.join("checks/mark.sh")).unwrap();
    repos.commit("STD-02 v3");
    // v4: R2 changes meaning, R4 changes again before any sync saw it, and
    // the rust part gains R7.
    edit(&rules, "version: 3", "version: 4");
    edit(&rules, "in one sentence", "in one short sentence");
    edit(&rules, "outlive its item", "outlive its closed item");
    for (number, kind) in [(2, "origin = \"seeded\""), (4, "origin = \"unrecorded\"")] {
        let file = two.join("rules.toml");
        let whole = std::fs::read_to_string(&file).unwrap();
        let (head, table) = whole.split_once(&format!("[R{number}]\n")).unwrap();
        let table = table.replacen(
            kind,
            &format!("changed = {{ version = 4, date = \"2026-05-01\" }}\n{kind}"),
            1,
        );
        write(&file, &format!("{head}[R{number}]\n{table}"));
    }
    append(
        &two.join("rust/rules.md"),
        "- **R7.** A Rust TODO MUST sit above its item.\n",
    );
    append(
        &two.join("rules.toml"),
        &facts(7, 4, "check = \"review\"\nsubgroup = \"rust\"\n"),
    );
    edit(
        &two.join("CHANGELOG.md"),
        "- v3",
        "- v4 (2026-05-01): sharper.\n- v3",
    );
    // STD-01 rewords R1 with no version, and retires R4 in v4.
    let rules = one.join("STD-01.md");
    let whole = std::fs::read_to_string(&rules).unwrap();
    let reworded = whole
        .lines()
        .map(|line| {
            if line.starts_with("- **R1.**") {
                format!("{line} Reworded.")
            } else if line.starts_with("- **R4.**") {
                "- **R4.** *Retired in v4.*".to_owned()
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    write(&rules, &format!("{reworded}\n"));
    edit(&rules, "version: 3", "version: 4");
    let file = one.join("rules.toml");
    let whole = std::fs::read_to_string(&file).unwrap();
    let (head, table) = whole.split_once("[R4]\nstate = \"live\"\n").unwrap();
    write(
        &file,
        &format!(
            "{head}[R4]\nstate = \"retired\"\n\
             retired = {{ version = 4, date = \"2026-05-01\" }}\n{table}"
        ),
    );
    repos.commit("STD-02 v4, STD-01 v4");
}

/// Each rule the preview gives, as `rule change needs_decision`.
fn verdicts(preview: &Value) -> Vec<String> {
    preview["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| {
            format!(
                "{} {} {}",
                rule["rule"].as_str().unwrap(),
                rule["change"].as_str().unwrap(),
                rule["needs_decision"]
            )
        })
        .collect()
}

#[test]
fn a_preview_several_versions_behind_says_what_the_next_sync_does_and_writes_nothing() {
    let repos = Repos::new("[\"cli\"]", DEVIATION);
    repos.json(&[]);
    evolve(&repos);
    // The canon retired STD-03, which the repository still declares.
    repos.declare("[\"cli\"]", "\"STD-01\", \"STD-02\", \"STD-03\"", DEVIATION);
    let before = tree(&repos.adopter);
    let data = tree(&repos.fx.root());

    let shown = repos.run(&["--dry-run"]);
    let mut preview = repos.json(&["--dry-run"]);

    assert_eq!(tree(&repos.adopter), before, "the preview wrote");
    assert_eq!(tree(&repos.fx.root()), data, "a preview only reports");
    assert_eq!(
        verdicts(&preview),
        [
            "STD-01 §R1 editorial false",
            "STD-01 §R4 retired false",
            "STD-02 §R1 changed false",
            "STD-02 §R2 changed true",
            "STD-02 §R4 new true",
            "STD-02 §R5 new false",
            "STD-02 §R6 new true",
            "STD-02 §R7 new false",
        ]
    );
    assert!(shown.status.success(), "{}", text(&shown.stderr));
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .assert("output/sync-dry-run.txt", &text(&shown.stdout));
    assert!(
        text(&shown.stderr).contains("dry run, nothing written"),
        "{}",
        text(&shown.stderr)
    );

    let mut synced = repos.json(&[]);

    let after = tree(&repos.adopter);
    assert!(!after.keys().any(|path| path.contains("ran-a-canon-script")));
    let vendored = |path: &&String| path.starts_with("docs/standards/");
    let mut changed: Vec<&String> = after
        .iter()
        .filter(|(path, bytes)| bytes.is_some() && before.get(*path) != Some(*bytes))
        .map(|(path, _)| path)
        .filter(vendored)
        .collect();
    changed.sort();
    let mut named: Vec<&str> = preview["written_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect();
    named.sort_unstable();
    assert_eq!(named, changed, "the sync wrote what the preview named");
    assert_eq!(preview["written"], changed.len());
    assert_eq!(
        preview["removed"],
        json!(["docs/standards/STD-02-todo-comments/checks/mark.sh"])
    );
    assert!(!after.contains_key("docs/standards/STD-02-todo-comments/checks/mark.sh"));
    // The rest of the object is the sync's own.
    assert_eq!(preview["dry_run"].take(), true);
    assert_eq!(synced["dry_run"].take(), false);
    assert_eq!(
        preview["retirements"].take()[0],
        "would remove retired STD-03 from [adopt] standards"
    );
    assert_eq!(
        synced["retirements"].take()[0],
        "removed retired STD-03 from [adopt] standards"
    );
    assert_eq!(preview, synced);
    assert_eq!(repos.json(&["--dry-run"])["rules"], json!([]));
}

#[test]
fn only_a_rule_of_a_part_that_applies_needs_a_decision() {
    let repos = Repos::new("[\"cli\"]", "");
    repos.json(&[]);
    evolve(&repos);
    let declined = "\n[[adopt.declined]]\nstandard = \"STD-02\"\nsubgroup = \"rust\"\n\
                    version = 2\nreason = \"none\"\ndecision = \"docs/decisions.md#rust\"\n";
    for (profile, rest, needs) in [
        ("[\"cli\"]", "", false),
        ("[\"rs\"]", "", true),
        ("[\"rust\"]", declined, false),
    ] {
        repos.declare(profile, "\"STD-01\", \"STD-02\"", rest);
        let preview = repos.json(&["--dry-run"]);
        let seventh = format!("STD-02 §R7 new {needs}");
        assert!(
            verdicts(&preview).contains(&seventh),
            "{profile} {rest}: {preview}"
        );
    }
}

#[test]
fn a_rule_whose_part_the_canon_put_in_force_needs_a_decision_with_its_text_unchanged() {
    let repos = Repos::new("[\"rust\"]", "");
    let part = repos.canon.join(TWO).join("rust/rules.md");
    edit(&part, "status: active", "status: draft");
    repos.commit("the rust part is a draft");
    repos.json(&[]);
    edit(&part, "status: draft", "status: active");
    repos.commit("the rust part is active");

    let preview = repos.json(&["--dry-run"]);

    assert_eq!(verdicts(&preview), ["STD-02 §R3 now_applies true"]);
}

#[test]
fn a_first_sync_and_a_step_back_list_what_they_bring() {
    let repos = Repos::new("[\"cli\"]", "");
    let first_shown = repos.run(&["--dry-run"]);
    let first = repos.json(&["--dry-run"]);
    repos.json(&[]);
    evolve(&repos);
    repos.json(&[]);

    let back_shown = repos.run(&["--dry-run", "--to", "HEAD~2"]);
    let back = repos.json(&["--dry-run", "--to", "HEAD~2"]);

    assert!(
        first_shown.status.success(),
        "{}",
        text(&first_shown.stderr)
    );
    let first_stdout = text(&first_shown.stdout);
    assert!(
        first_stdout.contains("STD-01  v3  newly vendored")
            && first_stdout.contains("STD-02  v2  newly vendored"),
        "{first_stdout}"
    );
    assert!(back_shown.status.success(), "{}", text(&back_shown.stderr));
    let back_stdout = text(&back_shown.stdout);
    assert!(
        back_stdout.contains("STD-01  v4 -> v3") && back_stdout.contains("STD-02  v4 -> v2"),
        "{back_stdout}"
    );
    assert_eq!(
        verdicts(&first),
        [
            "STD-01 §R1 new true",
            "STD-01 §R3 new true",
            "STD-01 §R4 new true",
            "STD-02 §R1 new false",
            "STD-02 §R2 new true",
            "STD-02 §R3 new false",
        ]
    );
    assert_eq!(
        verdicts(&back),
        [
            "STD-01 §R1 changed true",
            "STD-01 §R4 new true",
            "STD-02 §R1 changed false",
            "STD-02 §R2 changed true",
            "STD-02 §R4 retired false",
            "STD-02 §R5 retired false",
            "STD-02 §R6 retired false",
            "STD-02 §R7 retired false",
        ]
    );
}

#[test]
fn a_preview_refuses_as_a_sync_does_before_it_writes() {
    let repos = Repos::new("[]", "");
    let fx = &repos.fx;
    let clone = fx.elsewhere("clone");
    fx.git(
        fx.base(),
        &[
            "clone",
            "-q",
            repos.canon.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    append(&clone.join(TWO).join("why.md"), "\nLocal.\n");
    fx.git(&clone, &["commit", "-qam", "never pushed"]);
    let record = |url: &str, id: &str| {
        format!("[adopt]\nformat = 2\ncanon = \"{url}\"\nstandards = [\"{id}\"]\n")
    };
    let canon = repos.canon.to_str().unwrap();
    let from = |dir: &str, more: &[&str]| -> Vec<String> {
        ["--canon", dir]
            .iter()
            .chain(more)
            .map(ToString::to_string)
            .collect()
    };
    let nothing: fn(&Path) = |_| {};
    let case = |name, config, prepare, args, code| Case {
        name,
        config,
        prepare,
        args,
        code,
    };
    let good = record(URL, "STD-02");
    let missing = fx.elsewhere("missing").display().to_string();
    let mirrors = fx.elsewhere("mirrors").display().to_string();
    let cases = [
        case(
            "no-table",
            String::new(),
            nothing,
            from(canon, &[]),
            "adopt_not_declared",
        ),
        case(
            "unknown",
            record(URL, "STD-09"),
            nothing,
            from(canon, &[]),
            "standard_unknown",
        ),
        case(
            "no-mirror",
            good.clone(),
            nothing,
            Vec::new(),
            "canon_not_fetched",
        ),
        case(
            "no-rev",
            good.clone(),
            nothing,
            from(canon, &["--to", "nowhere"]),
            "rev_unknown",
        ),
        case(
            "block",
            good.clone(),
            |dir| write(&dir.join("AGENTS.md"), "<!-- canon:end -->\n"),
            from(canon, &[]),
            "block_malformed",
        ),
        case(
            "link",
            good.clone(),
            |dir| {
                std::fs::create_dir_all(dir.join("docs/standards")).unwrap();
                std::os::unix::fs::symlink(
                    "../../canon.toml",
                    dir.join("docs/standards/README.md"),
                )
                .unwrap();
            },
            from(canon, &[]),
            "vendored_link",
        ),
        case(
            "lock-format",
            good.clone(),
            |dir| {
                std::fs::create_dir_all(dir.join("docs/standards")).unwrap();
                write(&dir.join("docs/standards/canon.lock"), "format = 9\n");
            },
            from(canon, &[]),
            "format_unsupported",
        ),
        case(
            "unpublished",
            good.clone(),
            nothing,
            from(clone.to_str().unwrap(), &[]),
            "canon_commit_unpublished",
        ),
        case(
            "unreadable",
            record(&missing, "STD-02"),
            nothing,
            from(canon, &[]),
            "canon_source_unreadable",
        ),
        case(
            "no-mirrors",
            good.clone(),
            nothing,
            from(canon, &["--mirrors", &mirrors]),
            "canon_not_fetched",
        ),
        case("held", good, nothing, from(canon, &[]), "concurrent_edit"),
    ];
    for Case {
        name,
        config,
        prepare,
        args,
        code,
    } in &cases
    {
        let dir = fx.elsewhere(name);
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir.join("canon.toml"), config);
        prepare(&dir);
        let before = tree(&dir);
        let held = std::fs::File::open(&dir).unwrap();
        if *name == "held" {
            held.try_lock().unwrap();
        }
        for mode in [&["sync", "--dry-run", "--json"][..], &["sync", "--json"]] {
            let args: Vec<&str> = mode
                .iter()
                .copied()
                .chain(args.iter().map(String::as_str))
                .collect();
            let out = run(fx, &dir, &args);
            assert!(!out.status.success(), "{name}: {args:?} ran");
            let error: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(error["code"], *code, "{name}: {args:?}: {error}");
            assert_eq!(tree(&dir), before, "{name}: {args:?} wrote");
        }
    }
}

#[test]
fn a_change_confined_to_a_nested_item_lists_once_as_editorial() {
    let repos = Repos::new("[\"cli\"]", "");
    repos.json(&[]);
    let rules = repos.canon.join(TWO).join("STD-02.md");
    edit(
        &rules,
        "A TODO SHOULD say what is left in one sentence.",
        "A TODO SHOULD say what is left in one sentence.\n  - the item MUST be open.",
    );
    repos.commit("STD-02 R2 gains a nested item");
    repos.json(&[]);
    edit(
        &rules,
        "the item MUST be open.",
        "the item MUST NOT be open.",
    );
    repos.commit("STD-02 R2 nested item reworded");

    let preview = repos.json(&["--dry-run"]);

    assert_eq!(verdicts(&preview), ["STD-02 §R2 editorial false"]);
    let entry = preview["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule["rule"] == "STD-02 §R2")
        .expect("the nested change lists R2");
    assert_eq!(entry["change"], json!("editorial"));
    assert_eq!(
        entry["level"],
        json!("MUST"),
        "the nested MUST outranks the first line's SHOULD: {entry}"
    );
}

#[test]
fn a_format_one_rule_says_a_script_checks_it_only_when_the_canon_holds_that_script() {
    let fx = Fixture::new();
    let canon = fx.elsewhere("canon");
    support::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../canon-core/tests/fixture/canon"),
        &canon,
    );
    // STD-01 R4 names a script the canon holds.
    std::fs::create_dir_all(canon.join(ONE).join("checks")).unwrap();
    write(
        &canon.join(ONE).join("checks/ran.sh"),
        ": > ran-a-canon-script\n",
    );
    edit(
        &canon.join(ONE).join("rules.toml"),
        "refs = [\"note-b\"]\ncheck = \"review\"",
        "refs = [\"note-b\"]\ncheck = \"portable\"\nscript = \"checks/ran.sh\"",
    );
    // STD-02 R1 names a script with a control character, and R2 one the canon lacks.
    let two = canon.join(TWO).join("rules.toml");
    edit(
        &two,
        "script = \"checks/todo-item.sh\"",
        "script = \"checks/todo\\u001bitem.sh\"",
    );
    edit(
        &two,
        "check = \"review\"",
        "check = \"portable\"\nscript = \"checks/missing.sh\"",
    );
    let adopter = fx.elsewhere("repo");
    std::fs::create_dir_all(&adopter).unwrap();
    write(&adopter.join("AGENTS.md"), "# Agents\n");
    write(
        &adopter.join("canon.toml"),
        &format!("[adopt]\ncanon = \"{URL}\"\nstandards = [\"STD-01\", \"STD-02\"]\n"),
    );
    let repos = Repos { fx, canon, adopter };
    repos.fx.git(&repos.canon, &["init", "-q"]);
    repos.fx.serve(URL, &repos.canon);
    repos.commit("a format 1 canon");

    let preview = repos.json(&["--dry-run"]);

    assert_eq!(
        verdicts(&preview),
        [
            "STD-01 §R1 new true",
            "STD-01 §R3 new true",
            "STD-01 §R4 new false",
            "STD-02 §R1 new true",
            "STD-02 §R2 new true",
        ]
    );
    let reason = |rule: &str| -> String {
        preview["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["rule"] == rule)
            .expect("the rule is listed")["reason"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(reason("STD-01 §R4"), "checks/ran.sh checks it");
    for rule in ["STD-02 §R1", "STD-02 §R2"] {
        let said = reason(rule);
        assert!(
            !said.contains("checks it") && !said.contains("todo"),
            "{rule} claims a script that the canon does not hold: {said}"
        );
    }

    // A leading-dot path exists in the canon tree, but format 1 check.sh's
    // glob does not run it. Preview must therefore ask for a decision.
    write(&repos.canon.join(ONE).join("checks/.hidden.sh"), "exit 1\n");
    edit(
        &repos.canon.join(ONE).join("rules.toml"),
        "checks/ran.sh",
        "checks/.hidden.sh",
    );
    std::fs::remove_file(repos.canon.join(ONE).join("checks/ran.sh")).unwrap();
    repos.commit("a format 1 canon names a leading-dot script");

    let shown = repos.run(&["--dry-run"]);
    let preview = repos.json(&["--dry-run"]);
    assert!(
        text(&shown.stdout).contains("checks/.hidden.sh")
            && !text(&shown.stdout).contains("checks/.hidden.sh checks it"),
        "{}",
        text(&shown.stdout)
    );
    let hidden = preview["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule["rule"] == "STD-01 §R4")
        .expect("the leading-dot script rule is listed");
    assert_eq!(hidden["needs_decision"], json!(true));
    assert_eq!(
        hidden["reason"],
        json!("rules.toml names no script or gate for it; compare the repository with the rule")
    );
}
