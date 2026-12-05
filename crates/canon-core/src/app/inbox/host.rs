//! The deployment's `config.toml` in the data directory, pure: where its
//! inbox lives. Without an `[inbox]` table the built-in store holds the
//! items; with one, the command it names does, and the store is never read
//! or written for items (design §7, one backend per deployment).

use serde::Deserialize;
use std::time::Duration;

/// How long a backend call may run when `[inbox] timeout` says nothing.
const DEFAULT_TIMEOUT: u64 = 30;

/// The longest `[inbox] timeout` accepted, in seconds.
const MAX_TIMEOUT: u64 = 3600;

/// The whole of `config.toml`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Host {
    /// The command backend, when the deployment names one.
    pub(super) inbox: Option<Backend>,
}

/// `[inbox]`: the command that holds this deployment's items.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Backend {
    /// The program and its fixed arguments, run with no shell.
    pub(super) command: Vec<String>,
    /// Seconds one call may run.
    #[serde(default = "default_timeout")]
    pub(super) timeout: u64,
    /// Variables passed through beside `PATH` and `HOME`.
    #[serde(default)]
    pub(super) env: Vec<String>,
}

impl Backend {
    /// The deadline of one call.
    pub(super) fn deadline(&self) -> Duration {
        Duration::from_secs(self.timeout)
    }
}

/// Parse `config.toml`'s bytes, or say in one line why not.
pub(super) fn parse(bytes: &[u8]) -> Result<Host, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| String::from("not UTF-8"))?;
    let host: Host = toml::from_str(text).map_err(|err| one_line(&err.to_string()))?;
    if let Some(backend) = &host.inbox {
        if backend.command.first().is_none_or(String::is_empty) {
            return Err(String::from(
                "[inbox] command must name a program: command = [\"program\", \"arg\"]",
            ));
        }
        if !(1..=MAX_TIMEOUT).contains(&backend.timeout) {
            return Err(format!(
                "[inbox] timeout must be 1 to {MAX_TIMEOUT} seconds, not {}",
                backend.timeout
            ));
        }
        if let Some(name) = backend.env.iter().find(|name| !variable(name)) {
            return Err(format!(
                "[inbox] env names variables: {name:?} is not a variable name"
            ));
        }
    }
    Ok(host)
}

const fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT
}

/// Whether `name` is a variable name: a letter or `_`, then letters,
/// digits and `_`.
fn variable(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// A TOML error as one line.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
