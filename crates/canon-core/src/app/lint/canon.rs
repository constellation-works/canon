//! `lint`: read a canon's `canon.toml` and standards, then lint them.

use std::path::PathBuf;

use super::{Adopted, Error, Outcome};
use crate::composition::Ctx;
use crate::format::baseline;
use crate::format::config::{self, Adopt};
use crate::format::foresight::{self, FILE as FORESIGHT};
use crate::format::ledger;
use crate::format::lint::{self, Problem, Report, Severity, adopter};
use crate::format::vocabulary;
use crate::format::{File, FileKind, Tree};
use crate::git::{Error as GitError, Repository};
use crate::worktree::{Error as WorktreeError, Worktree};

/// The repository files a format 2 adopter's record is checked against:
/// read from the working tree or from one commit.
trait Files {
    /// How reading a file or listing paths can fail.
    type Error;

    /// The bytes of the regular file at `path`, or `None` when nothing
    /// readable as one is there: missing, a directory, a link or outside
    /// the root.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, Self::Error>;

    /// The repository's relative file paths, for `detect` globs.
    fn file_names(&self) -> Result<Vec<String>, Self::Error>;

    /// The regular files directly in `canon.certified/` named `STD-nn.tsv`,
    /// by path, with their bytes; none when the directory is absent, is a
    /// link or is not a directory.
    fn ledgers(&self) -> Result<Vec<(String, Vec<u8>)>, Self::Error>;
}

impl Files for Worktree {
    type Error = WorktreeError;

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, WorktreeError> {
        match self.read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(
                WorktreeError::NotFound { .. }
                | WorktreeError::NotRegular { .. }
                | WorktreeError::Link { .. }
                | WorktreeError::OutsideRoot { .. }
                | WorktreeError::NotDirectory { .. }
                | WorktreeError::NameInvalid { .. },
            ) => Ok(None),
            Err(other) => Err(other),
        }
    }

    fn file_names(&self) -> Result<Vec<String>, WorktreeError> {
        self.file_names()
    }

    fn ledgers(&self) -> Result<Vec<(String, Vec<u8>)>, WorktreeError> {
        // Any entry at the name that is not a directory (such as a regular
        // file, a FIFO or a socket) makes the walk's `read_dir` fail with
        // ENOTDIR, which `classify` reports as `NotRegular` at the name. Only
        // that error at the name itself is absent; the same error at a child
        // (`canon.certified/<child>`) is still a failure. A pre-check with
        // `is_file` would leave a window before the read, and would not catch
        // a FIFO or a socket, which are not regular files.
        let tree = match self.tree(ledger::DIRECTORY) {
            Ok(tree) => tree,
            Err(
                WorktreeError::NotFound { .. }
                | WorktreeError::NotDirectory { .. }
                | WorktreeError::Link { .. }
                | WorktreeError::OutsideRoot { .. }
                | WorktreeError::NameInvalid { .. },
            ) => return Ok(Vec::new()),
            Err(WorktreeError::NotRegular { ref path }) if path == ledger::DIRECTORY => {
                return Ok(Vec::new());
            }
            Err(other) => return Err(other),
        };
        Ok(ledger_entries(tree))
    }
}

/// One commit of a git repository, as a [`Files`] source.
struct Commit<'source>(&'source Repository, &'source str);

impl Files for Commit<'_> {
    type Error = GitError;

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, GitError> {
        match self.0.read(self.1, path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(
                GitError::NotFound { .. }
                | GitError::NotRegular { .. }
                | GitError::OutsideRoot { .. }
                | GitError::NotDirectory { .. }
                | GitError::NameInvalid { .. },
            ) => Ok(None),
            Err(other) => Err(other),
        }
    }

    fn file_names(&self) -> Result<Vec<String>, GitError> {
        self.0.file_names(self.1)
    }

    fn ledgers(&self) -> Result<Vec<(String, Vec<u8>)>, GitError> {
        Ok(ledger_entries(
            self.0.tree_or_empty(self.1, ledger::DIRECTORY)?,
        ))
    }
}

/// What reading the standards directory gave.
enum Read {
    /// No `path`: the declaration does not parse, and the lint says why.
    Nothing,
    /// The standards' files.
    Tree(Tree),
    /// A well-formed `path` names no directory beneath the root.
    Missing(String),
}

/// What linting the declaration and `[canon]` standards gave, before
/// checking `[adopt]` against the repository files.
struct Linted {
    /// The report so far.
    report: Report,
    /// The `[adopt]` table, when present.
    adopt: Option<Adopt>,
    /// Present when `canon.toml` holds `[adopt]` and no `[canon]`.
    adopter: Option<Adopted>,
}

/// Lint the canon in `dir`, from its working tree or at `rev`. When
/// `canon.toml` cannot be parsed, the standards are not read and the lint
/// reports the declaration's problem alone. A well-formed `path` that names
/// no directory beneath the root is a problem in the report, not a failure.
/// The `foresight.toml` in that directory is linted with the standards.
pub(super) fn canon(ctx: &Ctx<'_>, dir: PathBuf, rev: Option<String>) -> Result<Outcome, Error> {
    let (commit, report, adopter) = match rev {
        None => {
            let worktree = Worktree::new(dir.clone());
            let config = match worktree.read(config::FILE) {
                Ok(bytes) => match text(bytes) {
                    Ok(config) => config,
                    Err(report) => {
                        let commit = None;
                        return Ok(Outcome::Linted {
                            dir,
                            commit,
                            report,
                            adopter: None,
                        });
                    }
                },
                Err(WorktreeError::NotFound { .. }) => {
                    return Err(Error::NoConfig { dir, commit: None });
                }
                Err(other) => return Err(other.into()),
            };
            let read = match standards(&config) {
                None => Read::Nothing,
                Some(path) => match worktree.tree(&path) {
                    Ok(tree) => Read::Tree(probed(&worktree, &path, tree)?),
                    Err(
                        WorktreeError::OutsideRoot { .. }
                        | WorktreeError::Link { .. }
                        | WorktreeError::NotFound { .. }
                        | WorktreeError::NotRegular { .. },
                    ) => Read::Missing(path),
                    Err(other) => return Err(other.into()),
                },
            };
            let mut linted = linted(&config, read);
            if let Some(adopt) = &linted.adopt {
                linted
                    .report
                    .problems
                    .extend(adopter_record(adopt, &worktree)?);
            }
            (None, linted.report, linted.adopter)
        }
        Some(rev) => {
            let search_path = ctx.state().search_path().cloned();
            let repository = Repository::new(dir.clone(), search_path);
            let commit = repository.commit(&rev)?;
            let config = match repository.read(&commit, config::FILE) {
                Ok(bytes) => match text(bytes) {
                    Ok(config) => config,
                    Err(report) => {
                        let commit = Some(commit);
                        return Ok(Outcome::Linted {
                            dir,
                            commit,
                            report,
                            adopter: None,
                        });
                    }
                },
                Err(GitError::NotFound { .. }) => {
                    let commit = Some(commit);
                    return Err(Error::NoConfig { dir, commit });
                }
                Err(other) => return Err(other.into()),
            };
            let read = match standards(&config) {
                None => Read::Nothing,
                Some(path) => match repository.tree(&commit, &path) {
                    Ok(tree) => Read::Tree(tree),
                    // A name inside the directory that is not plain (a
                    // control character, say) is that file's error, not
                    // a missing directory.
                    Err(GitError::OutsideRoot { path: bad }) if bad != path => {
                        return Err(GitError::OutsideRoot { path: bad }.into());
                    }
                    Err(
                        GitError::OutsideRoot { .. }
                        | GitError::NotFound { .. }
                        | GitError::NotDirectory { .. },
                    ) => Read::Missing(path),
                    Err(other) => return Err(other.into()),
                },
            };
            let mut linted = linted(&config, read);
            if let Some(adopt) = &linted.adopt {
                let source = Commit(&repository, &commit);
                linted
                    .report
                    .problems
                    .extend(adopter_record(adopt, &source)?);
            }
            (Some(commit), linted.report, linted.adopter)
        }
    };
    Ok(Outcome::Linted {
        dir,
        commit,
        report,
        adopter,
    })
}

/// Every problem in an adopter's `[adopt]` declaration and, for format 2,
/// the files beside it in `worktree`, as `check` reports them. A failure to
/// read the record is the one problem: the read error's code and message,
/// at severity `error`. `lint` reads the record through [`adopter_record`]
/// and fails on the same error instead.
pub(crate) fn adopter_problems(adopt: &Adopt, worktree: &Worktree) -> Vec<Problem> {
    match adopter_record(adopt, worktree) {
        Ok(problems) => problems,
        Err(err) => vec![Problem {
            standard: "adopt".to_owned(),
            code: err.code(),
            severity: Severity::Error,
            message: err.to_string(),
        }],
    }
}

/// The lint of the declaration and of the standards `read` found, leaving
/// `[adopt]` for [`adopter_record`].
fn linted(config: &str, read: Read) -> Linted {
    let (report, parsed) = match read {
        Read::Nothing => lint::canon_without_adopt(config, &Tree::default()),
        Read::Tree(tree) => {
            let (mut report, parsed) = lint::canon_without_adopt(config, &tree);
            report.problems.extend(answers(config, &tree));
            (report, parsed)
        }
        Read::Missing(path) => {
            let (mut report, parsed) = lint::canon_without_adopt(config, &Tree::default());
            report.problems.push(missing(&path));
            (report, parsed)
        }
    };
    let (adopt, adopter) = match parsed {
        Some(parsed) => {
            let adopter = parsed.canon.is_none().then_some(()).and_then(|()| {
                parsed.adopt.as_ref().map(|adopt| Adopted {
                    standards: adopt.standards.len(),
                    format: adopt.format(),
                })
            });
            (parsed.adopt, adopter)
        }
        None => (None, None),
    };
    Linted {
        report,
        adopt,
        adopter,
    }
}

/// Every problem in an adopter's `[adopt]` declaration and, for format 2,
/// the files beside it: the vendored `vocabulary.toml` for its profile keys,
/// each decision for its path and anchor, the vendored `check.sh` for the
/// profile it was generated for, `canon.baseline`, and `canon.certified/`.
/// A file the vendored copy lacks is not checked; a format 1 record checks
/// only the `[adopt]` table.
fn adopter_record<Src: Files>(adopt: &Adopt, files: &Src) -> Result<Vec<Problem>, Src::Error> {
    let mut problems = lint::adopt_problems(adopt);
    if adopt.format() < 2 {
        return Ok(problems);
    }
    let vendored = |name: &str| format!("{}/{name}", adopt.path.trim_end_matches('/'));
    if let Some(bytes) = files.read(&vendored(vocabulary::FILE))? {
        let (found, _) = vocabulary::parse(&String::from_utf8_lossy(&bytes));
        if adopt.profile.is_some() {
            let names = files.file_names()?;
            problems.extend(adopter::undeclared(adopt, &found, &names));
        }
        problems.extend(adopter::profile_keys(adopt, &found));
    }
    let mut decisions = std::collections::BTreeMap::new();
    for path in decision_paths(adopt) {
        let text = files
            .read(&path)?
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        decisions.insert(path, text);
    }
    problems.extend(adopter::decisions(adopt, |path| {
        decisions.get(path).cloned().flatten()
    }));
    if let Some(bytes) = files.read(&vendored("check.sh"))? {
        problems.extend(adopter::checks_stale(
            adopt,
            &String::from_utf8_lossy(&bytes),
        ));
    }
    if let Some(bytes) = files.read(baseline::FILE)? {
        match std::str::from_utf8(&bytes) {
            Ok(text) => {
                problems.extend(adopter::baseline(adopt, text));
            }
            Err(err) => problems.push(Problem {
                standard: "adopt".to_owned(),
                code: "baseline_malformed",
                severity: Severity::Error,
                message: format!(
                    "{}: is not valid UTF-8 (invalid byte at offset {})",
                    baseline::FILE,
                    err.valid_up_to()
                ),
            }),
        }
    }
    for (path, bytes) in files.ledgers()? {
        let standard = path.rsplit('/').next().and_then(ledger::standard_of);
        if let Some(standard) = standard {
            match std::str::from_utf8(&bytes) {
                Ok(text) => {
                    problems.extend(adopter::ledger(&path, standard, text));
                }
                Err(err) => problems.push(Problem {
                    standard: "adopt".to_owned(),
                    code: "ledger_malformed",
                    severity: Severity::Error,
                    message: format!(
                        "{path}: is not valid UTF-8 (invalid byte at offset {})",
                        err.valid_up_to()
                    ),
                }),
            }
        }
    }
    Ok(problems)
}

/// The regular `STD-nn.tsv` ledger files in `tree`, prefixed with their
/// directory.
fn ledger_entries(tree: Tree) -> Vec<(String, Vec<u8>)> {
    tree.files
        .into_iter()
        .filter(|(name, file)| file.kind != FileKind::Other && ledger::standard_of(name).is_some())
        .map(|(name, file)| (format!("{}/{name}", ledger::DIRECTORY), file.bytes))
        .collect()
}

/// The path of every decision the record names that is a path beneath the
/// root, its anchor dropped.
fn decision_paths(adopt: &Adopt) -> Vec<String> {
    adopt
        .deviation
        .iter()
        .map(|deviation| deviation.decision.as_str())
        .chain(
            adopt
                .declined
                .iter()
                .map(|declined| declined.decision.as_str()),
        )
        .map(|decision| decision.split_once('#').map_or(decision, |(path, _)| path))
        .filter(|path| config::beneath(path))
        .map(str::to_owned)
        .collect()
}

/// The problem for a well-formed `path` that names no directory beneath
/// the root; `status` reports it too.
pub(crate) fn missing(path: &str) -> Problem {
    Problem {
        standard: "canon".to_owned(),
        code: "layout_missing",
        severity: Severity::Error,
        message: format!("canon.toml: path {path:?} names no directory beneath the canon root"),
    }
}

/// `tree` with an entry that is not a regular file at `foresight.toml` when
/// the working tree has one the tree cannot show: an empty directory holds
/// no file, so the tree leaves it out. A commit holds no empty directory.
fn probed(worktree: &Worktree, path: &str, mut tree: Tree) -> Result<Tree, Error> {
    let nested = format!("{FORESIGHT}/");
    let seen =
        tree.files.contains_key(FORESIGHT) || tree.files.keys().any(|key| key.starts_with(&nested));
    if !seen && worktree.exists(&format!("{path}/{FORESIGHT}"))? {
        let other = File {
            kind: FileKind::Other,
            bytes: Vec::new(),
        };
        tree.files.insert(FORESIGHT.to_owned(), other);
    }
    Ok(tree)
}

/// The problems of the canon's `foresight.toml`, when it has one. A
/// directory or a link at that name is not a regular file.
pub(crate) fn answers(config: &str, tree: &Tree) -> Vec<Problem> {
    let Some(canon) = config::read(config).ok().and_then(|parsed| parsed.canon) else {
        return Vec::new();
    };
    let nested = format!("{FORESIGHT}/");
    let directory = File {
        kind: FileKind::Other,
        bytes: Vec::new(),
    };
    let file = match tree.files.get(FORESIGHT) {
        Some(file) => file,
        None if tree.files.keys().any(|key| key.starts_with(&nested)) => &directory,
        None => return Vec::new(),
    };
    let invalid = |message: String| {
        vec![Problem {
            standard: FORESIGHT.to_owned(),
            code: "foresight_invalid",
            severity: Severity::Error,
            message,
        }]
    };
    if file.kind == FileKind::Other {
        return invalid(format!("{FORESIGHT}: is not a regular file"));
    }
    match std::str::from_utf8(&file.bytes) {
        Ok(text) => foresight::lint(text, &canon, tree),
        Err(err) => invalid(format!(
            "{FORESIGHT}: is not valid UTF-8 (invalid byte at offset {})",
            err.valid_up_to()
        )),
    }
}

/// The directory `[canon] path` names, when the declaration parses.
fn standards(config: &str) -> Option<String> {
    config::read(config).ok()?.canon.map(|canon| canon.path)
}

/// The bytes as text, or the report of a declaration that is not UTF-8
/// (docs/format.md): the standards are not read, as for a declaration that
/// does not parse.
fn text(bytes: Vec<u8>) -> Result<String, Report> {
    String::from_utf8(bytes).map_err(|err| {
        let offset = err.utf8_error().valid_up_to();
        let mut report = Report::default();
        report.problems.push(Problem {
            standard: "canon".to_owned(),
            code: "config_invalid",
            severity: Severity::Error,
            message: format!(
                "{}: is not valid UTF-8 (invalid byte at offset {offset})",
                config::FILE
            ),
        });
        report
    })
}
