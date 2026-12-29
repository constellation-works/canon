//! Builds the runtime from the captured environment; imports script.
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

/// Only these captured variables reach Git for `fetch`, the first fetch by
/// `adopt` and the direct source publication check by `sync` (STD-05).
/// They carry the operator's configuration, credential helpers, SSH agent
/// and proxies. All other Git calls are sealed, including the offline
/// mirror read for `sync --mirrors`.
const FETCH_VARS: [&str; 18] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SSH_AUTH_SOCK",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// What every command runs against: the [`State`], the data directory the
/// audit log lives in, and the clock. A test pins the clock with
/// `Runtime::with_clock(Clock::fixed(..))`.
pub type Runtime = cw_app::Runtime<State>;

/// What the runtime holds: the store, the search path a `git` child is
/// found on, where canon mirrors live with what a fetch's `git` gets, what
/// an adopter's `check.sh` gets, and the captured environment a configured
/// program (an inbox backend, scribe) draws its allowed variables from.
/// A surface names it only as the runtime's state, where a kit type asks
/// for it.
#[derive(Clone, Debug)]
pub struct State {
    store: Store,
    search_path: Option<OsString>,
    canons: Option<PathBuf>,
    fetch_vars: Vec<(OsString, OsString)>,
    check_vars: Vec<(OsString, OsString)>,
    env: Env,
}

impl State {
    /// `store`, with no search path: a command that runs `git` fails as
    /// `git_unavailable`. [`start`] adds the captured `PATH`.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self {
            store,
            search_path: None,
            canons: None,
            fetch_vars: Vec::new(),
            check_vars: Vec::new(),
            env: Env::default(),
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

    /// The same state, with canon mirrors under `canons` and networked `git`
    /// calls given `vars`.
    #[must_use]
    pub fn with_mirrors(self, canons: PathBuf, vars: Vec<(OsString, OsString)>) -> Self {
        Self {
            canons: Some(canons),
            fetch_vars: vars,
            ..self
        }
    }

    /// The same state, with an adopter's `check.sh` given `vars`.
    #[must_use]
    pub fn with_check_vars(self, vars: Vec<(OsString, OsString)>) -> Self {
        Self {
            check_vars: vars,
            ..self
        }
    }

    /// The same state, with the captured environment a configured program
    /// draws its allowed variables from. Without it such a program gets none.
    #[must_use]
    pub fn with_env(self, env: Env) -> Self {
        Self { env, ..self }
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

    /// The directory canon mirrors live in, `<data dir>/canons`.
    pub(crate) fn canons(&self) -> Option<&PathBuf> {
        self.canons.as_ref()
    }

    /// The variables a networked `git` call gets.
    pub(crate) fn fetch_vars(&self) -> &[(OsString, OsString)] {
        &self.fetch_vars
    }

    /// The variables an adopter's `check.sh` gets.
    pub(crate) fn check_vars(&self) -> &[(OsString, OsString)] {
        &self.check_vars
    }

    /// The captured environment, for an app that reads a declared variable
    /// (`setup`'s provider directories).
    pub(crate) fn env(&self) -> &Env {
        &self.env
    }

    /// The captured values of `names`, for a configured program's
    /// environment; a name not set is left out.
    pub(crate) fn vars<'a>(
        &self,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Vec<(OsString, OsString)> {
        names
            .into_iter()
            .filter_map(|name| Some((OsString::from(name), self.env.var(name)?.to_owned())))
            .collect()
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
    let captured = |names: &[&str]| -> Vec<(OsString, OsString)> {
        names
            .iter()
            .filter_map(|name| Some((OsString::from(name), env.var(name)?.to_owned())))
            .collect()
    };
    let state = State::new(Store::open(&root))
        .with_search_path(search_path)
        .with_mirrors(root.join("canons"), captured(&FETCH_VARS))
        .with_check_vars(captured(&crate::script::VARS))
        .with_env(env.clone());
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
