//! What every format 2 flow of `amend` works on: the canon as the change
//! would leave it, held in memory until it lints, then written whole.
//!
//! A [`Draft`] opens the canon under its lock and copies its standards
//! directory and its `canon.toml`. A flow edits the copy through a [`Book`]
//! (one standard, with its version at `HEAD`), and [`Draft::publish`] lints
//! the result, refuses what the change broke, and writes each file that
//! differs through the guarded writer of `canon.rs`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::canon::{self, Canon, Step};
use super::change::Op;
use super::edit::{budget, expect_head, invalid, next_version, pending_version, refused, version};
use super::text::{self, changelog, standard};
use super::{Amended, Error, Other};
use crate::composition::Ctx;
use crate::format::index::{self, Facts};
use crate::format::lint::{self, Problem, Severity};
use crate::format::part::{self, Part};
use crate::format::vocabulary::{self, Vocabulary};
use crate::format::{File, FileKind, Tree, config, listing};

/// A canon as one change would leave it.
pub(super) struct Draft {
    /// The canon as read, with its lock.
    pub(super) canon: Canon,
    /// The canon's root, as given.
    pub(super) dir: PathBuf,
    /// `canon.toml` as the change leaves it.
    pub(super) config: String,
    /// The standards directory as the change leaves it.
    pub(super) tree: Tree,
    /// Today, `YYYY-MM-DD`.
    pub(super) today: String,
}

impl Draft {
    /// Open the format 2 canon in `dir` for `op`.
    pub(super) fn open(
        ctx: &Ctx<'_>,
        dir: PathBuf,
        expected: Option<&str>,
        op: Op,
    ) -> Result<Self, Error> {
        let canon = canon::open_for(ctx, dir.clone(), expected)?;
        if canon.declaration.format < config::LATEST {
            return Err(refused(
                "format_unsupported",
                format!(
                    "op {} needs a format 2 canon and canon.toml says format {}; docs/format.md §9 gives the move to format 2",
                    op.name(),
                    canon.declaration.format
                ),
            ));
        }
        let config = canon.config.clone();
        let tree = canon.tree.clone();
        Ok(Self {
            canon,
            dir,
            config,
            tree,
            today: ctx.now().date().to_string(),
        })
    }

    /// The canon's `[canon]` table as the draft holds it.
    pub(super) fn declaration(&self) -> Result<config::Canon, Error> {
        config::read(&self.config)
            .ok()
            .and_then(|parsed| parsed.canon)
            .ok_or_else(|| {
                refused(
                    "config_invalid",
                    "canon.toml: the change would leave no readable [canon]".to_owned(),
                )
            })
    }

    /// The canon's vocabulary.
    pub(super) fn vocabulary(&self) -> Vocabulary {
        vocabulary::parse(&self.tree.text(vocabulary::FILE).unwrap_or_default()).0
    }

    /// The text of a file of the draft.
    pub(super) fn text(&self, path: &str) -> Option<String> {
        self.tree.text(path)
    }

    /// The lines of a file of the draft; none for a file that is absent.
    pub(super) fn lines(&self, path: &str) -> Vec<String> {
        self.text(path)
            .map(|text| text::lines(&text))
            .unwrap_or_default()
    }

    /// The standard `id`, read from the working tree and `HEAD`; `expect`
    /// is the version the caller read it at, checked when given.
    pub(super) fn book(&self, id: &str, expect: Option<u32>) -> Result<Book, Error> {
        if self.canon.retired(id) {
            return Err(refused(
                "standard_retired",
                format!("{id} is a retired standard id; a retired id is never reused"),
            ));
        }
        let (tree_dirs, head_dirs) = self.canon.directories();
        let Some(directory) = tree_dirs.get(id).cloned() else {
            let known: Vec<&str> = tree_dirs.keys().map(String::as_str).collect();
            let known = if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            };
            return Err(refused(
                "unknown_standard",
                format!(
                    "{id} is not a standard under {} (available: {known})",
                    self.canon.path
                ),
            ));
        };
        let main = format!("{id}.md");
        let head_version = match head_dirs.get(id) {
            Some(head) => {
                let text = self
                    .canon
                    .head
                    .text(&format!("{head}/{main}"))
                    .unwrap_or_default();
                version(&text)
                    .ok_or_else(|| invalid(id, &format!("{main} at HEAD has no valid version")))?
            }
            None => 0,
        };
        expect_head(id, head_version, expect)?;
        let text = self.text(&format!("{directory}/{main}")).ok_or_else(|| {
            invalid(
                id,
                &format!(
                    "{}/{directory}/{main} is missing or not a regular file in the working tree",
                    self.canon.path
                ),
            )
        })?;
        let pending = pending_version(id, head_version, &text)?;
        Ok(Book {
            id: id.to_owned(),
            directory,
            main,
            head_version,
            to_version: if pending {
                next_version(id, head_version)?
            } else {
                head_version
            },
            pending,
            bumped: false,
        })
    }

    /// The facts of `book`'s `rules.toml`.
    pub(super) fn facts(&self, book: &Book) -> Result<Facts, Error> {
        index::parse_facts(&self.text(&book.at(index::FILE)).unwrap_or_default())
            .map_err(|reason| invalid(&book.id, &format!("rules.toml: {reason}")))
    }

    /// The parts of `book` as the draft holds them, the common part first.
    pub(super) fn parts(&self, book: &Book) -> Vec<Part> {
        part::parts(&self.tree, &book.directory, &book.main)
    }

    /// Lint the draft and write it. An error the lint finds in a standard
    /// of `books` or under a name of `names` refuses the change, as does
    /// any error the canon did not have before it, and a rule that `HEAD`
    /// defines and the draft dropped or brought back. Returns each file
    /// written, relative to the root.
    pub(super) fn publish(&self, books: &[&Book], names: &[&str]) -> Result<Vec<String>, Error> {
        self.publish_over(books, names, |_| false)
    }

    /// [`Draft::publish`], except that an error the canon already had is not
    /// held against the change when `standing` accepts it.
    pub(super) fn publish_over(
        &self,
        books: &[&Book],
        names: &[&str],
        standing: impl Fn(&Problem) -> bool,
    ) -> Result<Vec<String>, Error> {
        let before = lint::canon(&self.canon.config, &self.canon.tree).problems;
        let affected: BTreeSet<&str> = books
            .iter()
            .map(|book| book.id.as_str())
            .chain(names.iter().copied())
            .collect();
        let mut problems: Vec<Problem> = lint::canon(&self.config, &self.tree)
            .problems
            .into_iter()
            .filter(|problem| problem.severity == Severity::Error)
            .filter(|problem| {
                let existed = before.contains(problem);
                let edited = affected.contains(problem.standard.as_str());
                Hold {
                    existed,
                    affected: edited,
                    standing: existed && edited && standing(problem),
                }
                .blocks()
            })
            .collect();
        for book in books {
            problems.extend(self.dropped(book));
        }
        if let Some(first) = problems.first() {
            return Err(Error::Unclean {
                standard: first.standard.clone(),
                first: first.message.clone(),
                problems,
            });
        }
        let steps = self.steps();
        self.canon.apply(&steps)?;
        Ok(steps.into_iter().map(|step| step.path).collect())
    }

    /// The outcome of a change to `book`, with the `rules` it wrote, the
    /// `files` written and the other standards it touched.
    pub(super) fn amended(
        &self,
        op: Op,
        book: &Book,
        rules: Vec<String>,
        files: Vec<String>,
        others: Vec<Other>,
    ) -> Amended {
        let directory = self.canon.at(&book.directory);
        let live = self
            .parts(book)
            .iter()
            .flat_map(|part| &part.rules)
            .filter(|bullet| !bullet.retired)
            .count();
        let mut follow_up = Vec::new();
        if book.bumped {
            follow_up.push(format!(
                "Show the diff of {directory}/ to the owner, then commit it as {} v{} with any other changes agreed for that version; amend commits nothing.",
                book.id, book.to_version
            ));
            follow_up.push(format!(
                "Adopters pick up {} v{} with canon sync once the commit is on the canon's branch.",
                book.id, book.to_version
            ));
        } else {
            follow_up.push(format!(
                "Commit the change to {directory}/; the version stays and amend commits nothing."
            ));
        }
        for other in &others {
            follow_up.push(format!(
                "Commit {}/ with it: {} is at v{}.",
                other.directory, other.standard, other.to_version
            ));
        }
        Amended {
            dir: self.dir.clone(),
            standard: book.id.clone(),
            op,
            rules,
            directory,
            from_version: book.head_version,
            to_version: book.to_version,
            pending: book.pending,
            files,
            warnings: budget(&self.canon, &book.id, live),
            follow_up,
            others,
        }
    }

    /// The rules `HEAD` defines in `book` that the draft no longer defines,
    /// or holds live again after `HEAD` retired them.
    fn dropped(&self, book: &Book) -> Vec<Problem> {
        let (_, head_dirs) = self.canon.directories();
        let Some(head) = head_dirs.get(&book.id) else {
            return Vec::new();
        };
        let committed = part::parts(&self.canon.head, head, &book.main);
        let now = self.parts(book);
        let mut problems = Vec::new();
        let mut flag = |code: &'static str, message: String| {
            problems.push(Problem::new(
                book.id.clone(),
                code,
                Severity::Error,
                message,
            ));
        };
        for rule in committed.iter().flat_map(|part| &part.rules) {
            let found = now
                .iter()
                .flat_map(|part| &part.rules)
                .find(|bullet| bullet.number == rule.number);
            match found {
                None => flag(
                    "rule_removed",
                    format!(
                        "{}: R{} is defined at HEAD and missing from the result; a number is retired in place",
                        book.id, rule.number
                    ),
                ),
                Some(bullet) if rule.retired && !bullet.retired => flag(
                    "rule_unretired",
                    format!(
                        "{}: R{} is retired at HEAD; a retired number is never reused",
                        book.id, rule.number
                    ),
                ),
                Some(_) => {}
            }
        }
        problems
    }

    /// Each file the draft leaves different from the working tree: files
    /// written first, then files removed, `canon.toml` last.
    fn steps(&self) -> Vec<Step> {
        let mut written = Vec::new();
        let mut removed = Vec::new();
        for (path, file) in &self.tree.files {
            let before = self.canon.tree.files.get(path);
            if before == Some(file) || file.kind == FileKind::Other {
                continue;
            }
            written.push(Step {
                path: self.canon.at(path),
                before: before.map(|file| file.bytes.clone()),
                after: Some(file.bytes.clone()),
                executable: file.kind == FileKind::Executable,
            });
        }
        for (path, file) in &self.canon.tree.files {
            if !self.tree.files.contains_key(path) && file.kind != FileKind::Other {
                removed.push(Step {
                    path: self.canon.at(path),
                    before: Some(file.bytes.clone()),
                    after: None,
                    executable: file.kind == FileKind::Executable,
                });
            }
        }
        written.extend(removed);
        if self.config != self.canon.config {
            written.push(Step {
                path: config::FILE.to_owned(),
                before: Some(self.canon.config.clone().into_bytes()),
                after: Some(self.config.clone().into_bytes()),
                executable: false,
            });
        }
        written
    }

    /// Give a file of the draft `content`, keeping its mode.
    pub(super) fn put(&mut self, path: &str, content: &str) {
        let kind = self
            .tree
            .files
            .get(path)
            .map_or(FileKind::Regular, |file| file.kind);
        self.tree.files.insert(
            path.to_owned(),
            File {
                kind,
                bytes: content.as_bytes().to_vec(),
            },
        );
    }

    /// Give a file of the draft `lines`.
    pub(super) fn put_lines(&mut self, path: &str, lines: &[String]) {
        self.put(path, &text::join(lines));
    }

    /// Give `book` the next version, once, and record `entry` in its
    /// changelog: the version's own entry, or a line under the entry the
    /// working tree already holds uncommitted.
    pub(super) fn bump(&mut self, book: &mut Book, entry: &str) -> Result<(), Error> {
        let version = next_version(&book.id, book.head_version)?;
        let kind = if book.pending || book.bumped {
            changelog::Entry::Pending(version)
        } else {
            changelog::Entry::Version(version)
        };
        let path = book.at("CHANGELOG.md");
        let mut lines = self.lines(&path);
        changelog::write(&mut lines, kind, entry, &self.today);
        self.put_lines(&path, &lines);
        let mut main = self.lines(&book.main_path());
        standard::stamp(&mut main, version, &self.today)
            .map_err(|reason| invalid(&book.id, &reason))?;
        self.put_lines(&book.main_path(), &main);
        book.to_version = version;
        book.bumped = true;
        Ok(())
    }

    /// Record `entry` in `book`'s changelog as an editorial change: the
    /// version stays.
    pub(super) fn note(&mut self, book: &Book, entry: &str) {
        let path = book.at("CHANGELOG.md");
        let mut lines = self.lines(&path);
        changelog::write(&mut lines, changelog::Entry::Editorial, entry, &self.today);
        self.put_lines(&path, &lines);
    }

    /// Write `facts` as `book`'s `rules.toml`, its tables in the order of
    /// the bullets, and regenerate its `INDEX.md`. A `rules.toml` that
    /// already says `facts` is kept as written.
    pub(super) fn seal(&mut self, book: &Book, facts: &Facts) {
        let parts = self.parts(book);
        let order: Vec<u32> = parts
            .iter()
            .flat_map(|part| part.rules.iter().map(|bullet| bullet.number))
            .collect();
        let held = self.text(&book.at(index::FILE)).unwrap_or_default();
        if index::parse_facts(&held).as_ref() != Ok(facts) {
            self.put(&book.at(index::FILE), &index::render_facts(facts, &order));
        }
        self.put(
            &book.at(listing::FILE),
            &listing::render(&book.id, &parts, facts),
        );
    }
}

/// One standard a change edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Book {
    /// `STD-nn`.
    pub(super) id: String,
    /// `STD-nn-<slug>`.
    pub(super) directory: String,
    /// `STD-nn.md`.
    pub(super) main: String,
    /// Its version at `HEAD`; `0` when it is not committed.
    pub(super) head_version: u32,
    /// The version the draft holds.
    pub(super) to_version: u32,
    /// Whether the working tree already held an uncommitted bump.
    pub(super) pending: bool,
    /// Whether this change took a version.
    pub(super) bumped: bool,
}

impl Book {
    /// A file of the standard, beneath the standards directory.
    pub(super) fn at(&self, file: &str) -> String {
        format!("{}/{file}", self.directory)
    }

    /// The standard's rules file, beneath the standards directory.
    pub(super) fn main_path(&self) -> String {
        self.at(&self.main)
    }

    /// A file of the part `key` (`None` for the common part) beneath the
    /// standards directory: the rules file for `rules.md`, else the part's
    /// own `why.md`, `checks.md` or `exemplars.md`.
    pub(super) fn part_file(&self, key: Option<&str>, file: &str) -> String {
        match key {
            None if file == part::SUBGROUP_RULES => self.main_path(),
            None => self.at(file),
            Some(key) => self.at(&format!("{key}/{file}")),
        }
    }

    /// The standard as a multi-standard change reports it.
    pub(super) fn other(&self, canon: &Canon) -> Other {
        Other {
            standard: self.id.clone(),
            directory: canon.at(&self.directory),
            from_version: self.head_version,
            to_version: self.to_version,
        }
    }
}

/// Whether one lint error is held against a change.
///
/// A problem the working tree did not already have is held. So is a problem
/// in a standard the change edits, unless `standing` exempts it. The
/// exemption is how a principle-number gap already present at the largest
/// principle number does not refuse a change or a retire; a new gap is held
/// even when that exemption would accept it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hold {
    /// The working tree already reported this same problem.
    pub(super) existed: bool,
    /// The problem names a standard this change edits.
    pub(super) affected: bool,
    /// The change exempts this problem. Read only when it already existed
    /// in a standard this change edits.
    pub(super) standing: bool,
}

impl Hold {
    /// Whether publication must refuse because of this problem.
    #[must_use]
    pub(super) fn blocks(self) -> bool {
        !self.existed || (self.affected && !self.standing)
    }
}
