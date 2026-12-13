//! What a repository's history and tree say about rule citations, for
//! upkeep's signals and health's counts: the citations in the tree at a
//! commit, the commit messages that cite a rule, the commits that changed
//! a path, and when a commit, a file or a line was made. Each read is one
//! bounded `git` call.

use super::{Error, Repository, object, plain, translate};
use cw_git::{Call, Rev};

/// The most bytes one history read may print.
const HISTORY_CAP: usize = 64 << 20;

/// The extended pattern of a citation's start, `STD-nn` then `§`, which a
/// read narrows to before the parser reads it whole.
const CITED: &str = "[Ss][Tt][Dd]-[0-9]+(@[0-9]+)?[[:space:]]*§";

/// The extended pattern of a principle citation's start, `CP-n`.
const PRINCIPLE: &str = "[Cc][Pp]-[0-9]";

/// A citation-bearing line of a tracked file at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cited {
    /// The file, relative to the root.
    pub path: String,
    /// The line, whole.
    pub line: String,
}

/// A commit whose message cites a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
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
    pub fn commit_time(&self, commit: &str) -> Result<i64, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(&Call::new(CALL).flag("-1").flag("--format=%ct").rev(&rev))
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
    pub fn cited_lines(&self, commit: &str) -> Result<Vec<Cited>, Error> {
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
    /// principle, `STD-nn §` or `CP-n`, in path order. A file listed may
    /// still cite nothing once read whole.
    ///
    /// # Errors
    ///
    /// [`Error`] when the commit is unknown, or `git` fails or prints past
    /// its cap.
    pub fn citing_paths(&self, commit: &str) -> Result<Vec<String>, Error> {
        const CALL: &str = "grep";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &Call::new(CALL)
                    .flag("-I")
                    .flag("-l")
                    .flag("--null")
                    .flag("--no-color")
                    .flag("-E")
                    .value("-e", CITED)
                    .value("-e", PRINCIPLE)
                    .rev(&rev)
                    .exits(&[0, 1])
                    .stdout_cap(HISTORY_CAP),
            )
            .map_err(|err| translate(err, ""))?;
        let prefix = format!("{}:", commit.as_str());
        Ok(reply
            .stdout
            .split(|byte| *byte == 0)
            .filter_map(|record| {
                let path = std::str::from_utf8(record).ok()?.strip_prefix(&prefix)?;
                Some(path.to_owned())
            })
            .collect())
    }

    /// Every commit reachable from `commit` whose message holds a citation
    /// start, newest first.
    ///
    /// # Errors
    ///
    /// [`Error`] when the commit is unknown, or `git` fails or prints past
    /// its cap.
    pub fn cited_messages(&self, commit: &str) -> Result<Vec<Message>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, ""))?;
        let reply = git
            .run(
                &Call::new(CALL)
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
    pub fn commits(&self, commit: &str, path: &str) -> Result<Vec<String>, Error> {
        const CALL: &str = "log";
        let git = self.git(CALL)?;
        let commit = object(&git, commit)?;
        let path = plain(path)?;
        let rev = Rev::new(commit.as_str()).map_err(|err| translate(err, &path))?;
        let reply = git
            .run(
                &Call::new(CALL)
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
    pub fn changed_at(&self, commit: &str, path: &str) -> Result<Option<i64>, Error> {
        self.time_of(commit, path, None)
    }

    /// The committer time of the first commit at or before `commit` that
    /// changed how many matches of the extended `pattern` `path` holds;
    /// `None` when none did.
    ///
    /// # Errors
    ///
    /// As for [`Repository::changed_at`].
    pub fn added_at(&self, commit: &str, path: &str, pattern: &str) -> Result<Option<i64>, Error> {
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
        let mut call = Call::new(CALL).flag("--format=%ct");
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
