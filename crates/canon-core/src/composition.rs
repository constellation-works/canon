//! Builds the runtime from the captured environment; imports no sibling modules.
//!
//! Composition (STD-02 R2): what every command runs against, built once
//! from the environment the binary's `main` captured.
//!
//! [`start`] resolves the data directory from the captured [`Env`] and the
//! `--root` the surface was given, opens the [`Store`] there, and builds the
//! kit's [`cw_app::Runtime`] over it, which audits to the same directory and
//! reads the system clock. The process environment is read once, by
//! `capture_env()` (the `environment` module), called from `main`; everything
//! here is a pure function of that value, so a test builds one with
//! `Env::from_vars` (`clippy.toml` refuses any other read of the process).

use canon_store::Store;
use cw_app::Env;
use cw_app::env::{HOME, ROOT};
use cw_base::Kind;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The program's name. The kit derives its variables from it
/// (`CANON_ROOT`, `CANON_FORMAT`, `CANON_LOG`) and its default data
/// directory (`$HOME/.canon`).
pub const APP: &str = "canon";

/// What every command runs against: the [`State`], the data directory the
/// audit log lives in, and the clock. A test pins the clock with
/// `Runtime::with_clock(Clock::fixed(..))`.
pub type Runtime = cw_app::Runtime<State>;

/// What the runtime holds: the store, and the search path a `git` child is
/// found on. A surface names it only as the runtime's state, where a kit
/// type asks for it.
#[derive(Clone, Debug)]
pub struct State {
    store: Store,
    search_path: Option<OsString>,
}

impl State {
    /// `store`, with no search path: a command that runs `git` fails as
    /// `git_unavailable`. [`start`] adds the captured `PATH`.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self {
            store,
            search_path: None,
        }
    }

    /// The same state, with `git` found on `search_path`.
    #[must_use]
    pub fn with_search_path(self, search_path: Option<OsString>) -> Self {
        Self {
            search_path,
            ..self
        }
    }

    /// The store.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The search path a `git` child is found on.
    pub(crate) fn search_path(&self) -> Option<&OsString> {
        self.search_path.as_ref()
    }
}

/// What a flow runs against: the state, the clock and the client.
pub(crate) type Ctx<'a> = cw_app::Ctx<'a, State>;

/// Why composition could not resolve what an app runs against.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    /// No data directory could be resolved.
    #[error(
        "no data directory: pass --root <dir> or set {} ({} is not set either)",
        ROOT.name_for(APP),
        HOME.name_for(APP)
    )]
    NoDataDir,
}

impl Error {
    /// A stable `snake_case` code for this failure, for machine output
    /// (STD-01 R19). Adding a code is fine; changing one is a breaking change.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::NoDataDir => "no_data_dir",
        }
    }

    /// How this failure is classified.
    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::NoDataDir => Kind::Config,
        }
    }
}

/// Composition's one translator into the workspace's error type
/// (STD-02 R12).
impl From<Error> for cw_base::Error {
    fn from(err: Error) -> Self {
        Self::new(err.kind(), err.code(), err)
    }
}

/// Build the runtime every command of this invocation runs against.
/// Data directory precedence: `root` (the `--root` flag) > `CANON_ROOT` >
/// `$HOME/.canon`. Creates nothing: the store creates the directory on
/// its first write, the audit log on its first line.
///
/// # Errors
///
/// `no_data_dir` when nothing names a data directory.
pub fn start(env: &Env, root: Option<&Path>) -> Result<Runtime, cw_base::Error> {
    let root = data_dir(env, root)?;
    tracing::debug!(root = ?root, "resolved data directory");
    let search_path = env.var("PATH").map(ToOwned::to_owned);
    let state = State::new(Store::open(&root)).with_search_path(search_path);
    Ok(Runtime::new(&root, state))
}

/// The data directory, resolved by the kit from the captured environment.
pub(crate) fn data_dir(env: &Env, root: Option<&Path>) -> Result<PathBuf, Error> {
    // The kit's resolution fails only when nothing names a directory; the
    // template keeps its own code and message for that, naming its flag.
    env.app(APP)
        .data_dir(root)
        .map_err(|_no_data_dir| Error::NoDataDir)
}
