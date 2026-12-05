//! A canon's mirror under the data directory: the one place canon touches
//! the network (design §5.2).
//!
//! A mirror is a clone with no checkout at `<data dir>/canons/<key>`, the
//! key being the URL made safe as one directory name. It is a working
//! repository, not a bare one, so [`super::Repository`] reads it like any
//! clone; its default commit is `origin/HEAD`, the remote's default branch
//! as of the last fetch. Unlike every other read, `git` runs here with the
//! operator's profile and an allow-listed environment, so their credential
//! helpers, ssh agent and proxies apply.

use super::{Error, Repository, translate};
use crate::worktree::Worktree;
use cw_git::{Call, Git};
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// The ref a mirror's default commit is read from.
pub const DEFAULT_REV: &str = "refs/remotes/origin/HEAD";

/// The deadline of a clone or a fetch, which crosses the network.
const DEADLINE: Duration = Duration::from_secs(300);

/// A canon's mirror.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mirror {
    url: String,
    canons: PathBuf,
    key: String,
    vars: Vec<(OsString, OsString)>,
}

impl Mirror {
    /// The mirror of `url` under `canons`, fetched with the operator's
    /// variables `vars`.
    ///
    /// # Errors
    ///
    /// [`Error::UrlInvalid`] when the URL is empty, starts with `-`, holds
    /// a control character, or leaves no name for its directory.
    pub fn new(url: &str, canons: PathBuf, vars: Vec<(OsString, OsString)>) -> Result<Self, Error> {
        let invalid = || Error::UrlInvalid {
            url: url.to_owned(),
        };
        if url.is_empty() || url.starts_with('-') || url.chars().any(char::is_control) {
            return Err(invalid());
        }
        let key = key(url).ok_or_else(invalid)?;
        Ok(Self {
            url: url.to_owned(),
            canons,
            key,
            vars,
        })
    }

    /// The mirror's directory.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.canons.join(&self.key)
    }

    /// Whether the mirror has been fetched.
    #[must_use]
    pub fn exists(&self) -> bool {
        Worktree::new(self.path()).holds_git()
    }

    /// The mirror as a repository to read commits from, finding `git` on
    /// `search_path`.
    #[must_use]
    pub fn repository(&self, search_path: Option<OsString>) -> Repository {
        Repository::new(self.path(), search_path)
    }

    /// Clone the mirror, or bring an existing one up to date.
    ///
    /// # Errors
    ///
    /// [`Error`] when the canons directory cannot be made or `git` fails.
    pub fn fetch(&self) -> Result<Fetched, Error> {
        if self.exists() {
            let root = resolved(&Worktree::new(self.path()), "fetch")?;
            let git = self.git(root);
            run(
                &git,
                &Call::new("fetch")
                    .flag("--quiet")
                    .flag("--prune")
                    .flag("origin"),
            )?;
            run(
                &git,
                &Call::new("remote")
                    .flag("set-head")
                    .flag("origin")
                    .flag("--auto"),
            )?;
            return Ok(Fetched::Updated);
        }
        let canons = Worktree::new(self.canons.clone());
        canons.make_root().map_err(|err| Error::Failed {
            call: "clone",
            status: None,
            detail: err.to_string(),
        })?;
        let root = resolved(&canons, "clone")?;
        run(
            &self.git(root),
            &Call::new("clone")
                .flag("--quiet")
                .flag("--no-checkout")
                .path(&self.url)
                .path(&self.key),
        )?;
        Ok(Fetched::Cloned)
    }

    /// `git` at `root` with the operator's profile.
    fn git(&self, root: PathBuf) -> Git {
        Git::operator(root, self.vars.clone()).deadline(DEADLINE)
    }
}

/// What a fetch did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetched {
    /// The mirror was cloned.
    Cloned,
    /// An existing mirror was updated.
    Updated,
}

/// Run `call`, translating the kit's failure.
fn run(git: &Git, call: &Call) -> Result<(), Error> {
    git.run(call)
        .map(|_reply| ())
        .map_err(|err| translate(err, ""))
}

/// The physical path of `worktree`'s root.
fn resolved(worktree: &Worktree, call: &'static str) -> Result<PathBuf, Error> {
    worktree.resolved().map_err(|err| Error::Failed {
        call,
        status: None,
        detail: format!("cannot change to {err}"),
    })
}

/// `url` as one directory name: its scheme and user dropped, every run of
/// characters other than letters, digits, `.`, `_` and `-` made one `-`,
/// a trailing `.git` dropped, and no leading or trailing `-` or `.`.
#[must_use]
pub fn key(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest
        .split_once('@')
        .filter(|(user, _)| !user.contains('/'))
        .map_or(rest, |(_, rest)| rest);
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut out = String::with_capacity(rest.len());
    for ch in rest.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches(['-', '.']);
    (!out.is_empty()).then(|| out.to_owned())
}
