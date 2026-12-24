//! What a repository's history and tree say about rule citations, for
//! upkeep's signals and health's counts: the citations in the tree at a
//! commit, the commit messages that cite a rule, the commits that changed
//! a path, and when a commit, a file or a line was made. Every `git` call is
//! bounded.

use cw_git::{Call, Rev};
use std::collections::BTreeSet;

use super::{Error, Repository, log_options, object, plain, translate};

/// POSIX `[[:space:]]`, or a Unicode space [`char::is_whitespace`] accepts
/// that POSIX space does not. Each extra space is a literal, not a bracket
/// expression, so a byte-oriented search matches the character.
macro_rules! cited_break {
    () => {
        concat!(
            "([[:space:]]|",
            "\u{0085}|",
            "\u{00a0}|",
            "\u{1680}|",
            "\u{2000}|\u{2001}|\u{2002}|\u{2003}|",
            "\u{2004}|\u{2005}|\u{2006}|\u{2007}|",
            "\u{2008}|\u{2009}|\u{200a}|",
            "\u{2028}|\u{2029}|\u{202f}|",
            "\u{205f}|",
            "\u{3000})"
        )
    };
}

/// The most bytes one history read may print.
const HISTORY_CAP: usize = 64 << 20;

/// The extended pattern of a citation's start, `STD-nn` then `§`, which a
/// read narrows to before the parser reads that line or message whole.
/// [`Repository::citing_paths`] does not use it: status reads each file
/// whole, and a citation may omit `§`, break across lines, or put Unicode
/// whitespace before `§`.
const CITED: &str = "[Ss][Tt][Dd]-[0-9]+(@[0-9]+)?[[:space:]]*§";

/// The extended pattern of a principle citation's start, `CP-n`.
const PRINCIPLE: &str = "[Cc][Pp]-[0-9]";

/// A citation start one line can hold: `STD-nn` or `STD-nn@v`, then `§`
/// (whitespace optional) or whitespace and `Rn` or `Pn`.
const CITED_ON_LINE: &str = concat!(
    "[Ss][Tt][Dd]-[0-9]+(@[0-9]+)?(",
    cited_break!(),
    "*§|",
    cited_break!(),
    "+[RrPp][0-9])"
);

/// A standard id at the end of a line. Git does not match across a line
/// break, and the break is whitespace to the parser, so `STD-nn` then
/// `§Rn` on the next line is still a candidate.
const CITED_AT_END: &str = concat!("[Ss][Tt][Dd]-[0-9]+(@[0-9]+)?", cited_break!(), "*$");

/// A citation-bearing line of a tracked file at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cited {
    /// The file, relative to the root.
    pub path: String,
    /// The line, whole.
    pub line: String,
}

/// Citation candidates and whether any tracked blob was unavailable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CitationPaths {
    /// Candidate paths found in available blobs.
    pub paths: Vec<String>,
    /// At least one tracked blob could not be read.
    pub incomplete: bool,
}

/// A commit whose message cites a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    /// The commit id.
    pub commit: String,
    /// The committer time, in seconds since the epoch.
    pub time: i64,
    /// The message, whole.
    pub text: String,
}

impl Repository {
    /// The committer time of `commit`, in seconds since the epoch.
    ///
    /// # Errors
    ///
    /// [`Error`] when the commit is unknown or `git` fails or prints no
    /// time.
    pub(crate) fn commit_time(&self, commit: &str) -> Result<i64, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &log_options(Call::new(CALL))
                    .flag("-1")
                    .flag("--format=%ct")
                    .rev(&rev),
            )
            .map_err(|err| translate(err, ""))?;
        time(&reply.stdout).ok_or(Error::Unreadable { call: CALL })
    }

    /// Every line of a text file tracked at `commit` that holds a citation
    /// start, `STD-nn §`, in path order.
    ///
    /// # Errors
    ///
    /// [`Error`] when the commit is unknown, or `git` fails or prints past
    /// its cap.
    pub(crate) fn cited_lines(&self, commit: &str) -> Result<Vec<Cited>, Error> {
        const CALL: &str = "grep";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("-I")
                    .flag("--null")
                    .flag("--no-color")
                    .flag("-E")
                    .value("-e", CITED)
                    .rev(&rev)
                    .exits(&[0, 1])
                    .stdout_cap(HISTORY_CAP),
            )
            .map_err(|err| translate(err, ""))?;
        let prefix = format!("{}:", commit.as_str());
        let text = String::from_utf8_lossy(&reply.stdout);
        Ok(text
            .lines()
            .filter_map(|record| {
                let (path, line) = record.strip_prefix(&prefix)?.split_once('\0')?;
                Some(Cited {
                    path: path.to_owned(),
                    line: line.to_owned(),
                })
            })
            .collect())
    }

    /// Every text file tracked at `commit` that may cite a rule or a
    /// principle, in path order, with an incomplete flag when a tracked blob
    /// is unavailable locally. A rule citation may be `STD-nn Rn` or
    /// `STD-nn §Rn`, with Unicode whitespace, or an id that ends a line
    /// so the citation continues after the break. A file listed may still
    /// cite nothing once read whole.
    ///
    /// # Errors
    ///
    /// [`Error`] when the commit is unknown, or `git` fails or prints past
    /// its cap.
    pub(crate) fn citing_paths(&self, commit: &str) -> Result<CitationPaths, Error> {
        const CALL: &str = "grep";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        // Asking for a missing blob's size makes some Git builds die, and so
        // does `grep`, so the walk names what is missing first; the sealed
        // Git fetches none of it. An incomplete tree is not grepped: every
        // available blob is a candidate, and status reads each whole.
        let walk = git
            .run(
                &Call::new("rev-list")
                    .flag("--objects")
                    .flag("--no-walk")
                    .flag("--missing=print")
                    .rev(&rev)
                    .stdout_cap(HISTORY_CAP),
            )
            .map_err(|err| translate(err, ""))?;
        let missing: BTreeSet<&[u8]> = walk
            .stdout
            .split(|byte| *byte == b'\n')
            .filter_map(|line| line.strip_prefix(b"?"))
            .collect();
        if !missing.is_empty() {
            let listing = git
                .run(
                    &Call::new("ls-tree")
                        .flag("-r")
                        .flag("-z")
                        .rev(&rev)
                        .stdout_cap(HISTORY_CAP),
                )
                .map_err(|err| translate(err, ""))?;
            return Ok(CitationPaths {
                paths: available(&listing.stdout, &missing),
                incomplete: true,
            });
        }
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("-I")
                    .flag("-l")
                    .flag("--null")
                    .flag("--no-color")
                    .flag("-E")
                    .value("-e", CITED_ON_LINE)
                    .value("-e", CITED_AT_END)
                    .value("-e", PRINCIPLE)
                    .rev(&rev)
                    .exits(&[0, 1])
                    .stdout_cap(HISTORY_CAP),
            )
            .map_err(|err| translate(err, ""))?;
        let prefix = format!("{}:", commit.as_str());
        let paths = reply
            .stdout
            .split(|byte| *byte == 0)
            .filter_map(|record| {
                let path = std::str::from_utf8(record).ok()?.strip_prefix(&prefix)?;
                Some(path.to_owned())
            })
            .collect();
        Ok(CitationPaths {
            paths,
            incomplete: false,
        })
    }

    /// Every commit reachable from `commit` whose message holds a citation
    /// start, newest first.
    ///
    /// # Errors
    ///
    /// [`Error`] when the commit is unknown, or `git` fails or prints past
    /// its cap.
    pub(crate) fn cited_messages(&self, commit: &str) -> Result<Vec<Message>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &log_options(Call::new(CALL))
                    .flag("-E")
                    .value("--grep", CITED)
                    .flag("--format=%H%x00%ct%x00%B%x1e")
                    .rev(&rev)
                    .stdout_cap(HISTORY_CAP),
            )
            .map_err(|err| translate(err, ""))?;
        let text = String::from_utf8_lossy(&reply.stdout);
        Ok(text
            .split('\u{1e}')
            .filter_map(|record| {
                let mut parts = record.trim_start_matches('\n').splitn(3, '\0');
                let commit = parts.next()?.to_owned();
                let time = parts.next()?.parse().ok()?;
                let text = parts.next()?.to_owned();
                (!commit.is_empty()).then_some(Message { commit, time, text })
            })
            .collect())
    }

    /// Every commit reachable from `commit` that changed `path`, newest
    /// first: the versions of a file `health` counts rule changes across.
    /// Every merge's side is walked (`--full-history`), so a commit on a
    /// branch whose result one parent already holds is still listed.
    /// Renames are not followed: a path is its history under that name.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, the commit is unknown,
    /// or `git` fails or prints past its cap.
    pub(crate) fn commits(&self, commit: &str, path: &str) -> Result<Vec<String>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let path = plain(path)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, &path))?;
        let reply = git
            .run(
                &log_options(Call::new(CALL))
                    .flag("--format=%H")
                    .flag("--full-history")
                    .rev(&rev)
                    .path(path.as_str())
                    .stdout_cap(HISTORY_CAP),
            )
            .map_err(|err| translate(err, &path))?;
        Ok(String::from_utf8_lossy(&reply.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// The committer time of the last commit at or before `commit` that
    /// changed `path`; `None` when none did.
    ///
    /// # Errors
    ///
    /// [`Error`] when `path` is not plain segments, the commit is unknown,
    /// or `git` fails.
    pub(crate) fn changed_at(&self, commit: &str, path: &str) -> Result<Option<i64>, Error> {
        self.time_of(commit, path, None)
    }

    /// The committer time of the first commit at or before `commit` that
    /// changed how many matches of the extended `pattern` `path` holds;
    /// `None` when none did.
    ///
    /// # Errors
    ///
    /// As for [`Repository::changed_at`].
    pub(crate) fn added_at(
        &self,
        commit: &str,
        path: &str,
        pattern: &str,
    ) -> Result<Option<i64>, Error> {
        self.time_of(commit, path, Some(pattern))
    }

    /// The time of the last commit changing `path`, or with `pattern`, of
    /// the first changing how often `path` matches it.
    fn time_of(
        &self,
        commit: &str,
        path: &str,
        pattern: Option<&str>,
    ) -> Result<Option<i64>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let path = plain(path)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, &path))?;
        let mut call = log_options(Call::new(CALL)).flag("--format=%ct");
        call = match pattern {
            Some(pattern) => call
                .value("-S", pattern)
                .flag("--pickaxe-regex")
                .flag("--reverse"),
            None => call.flag("-1"),
        };
        let reply = git
            .run(&call.rev(&rev).path(path.as_str()))
            .map_err(|err| translate(err, &path))?;
        let first = reply
            .stdout
            .split(|byte| *byte == b'\n')
            .next()
            .unwrap_or_default();
        if first.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        time(first)
            .map(Some)
            .ok_or(Error::Unreadable { call: CALL })
    }
}

/// A committer time printed by `%ct`.
fn time(stdout: &[u8]) -> Option<i64> {
    std::str::from_utf8(stdout).ok()?.trim().parse().ok()
}

/// The path of every blob in an `ls-tree -r -z` listing whose id `missing`
/// does not hold; a path that is not UTF-8 is left out.
fn available(listing: &[u8], missing: &BTreeSet<&[u8]>) -> Vec<String> {
    listing
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let tab = entry.iter().position(|byte| *byte == b'\t')?;
            let mut meta = entry[..tab].split(|byte| *byte == b' ').skip(1);
            let (kind, id) = (meta.next()?, meta.next()?);
            if kind != b"blob" || missing.contains(id) {
                return None;
            }
            Some(std::str::from_utf8(&entry[tab + 1..]).ok()?.to_owned())
        })
        .collect()
}
