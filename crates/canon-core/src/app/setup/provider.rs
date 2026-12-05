//! Where each provider keeps what `canon setup` installs: its home, the
//! directory files are written under, and the files, read from the captured
//! environment. User scope, as formation's `init` writes.

use super::Provider;
use super::payload::{ANTIGRAVITY, SKILL};
use crate::worktree::Worktree;
use cw_app::{Env, EnvVar};
use std::path::{Path, PathBuf};

/// Claude Code's configuration directory, when not `~/.claude`.
pub const CLAUDE_CONFIG_DIR: EnvVar = EnvVar::global(
    "CLAUDE_CONFIG_DIR",
    "Claude Code's configuration directory, where `setup` installs the skill.",
)
.with_default("`$HOME/.claude`");

/// Codex's home, when not `~/.codex`.
pub const CODEX_HOME: EnvVar = EnvVar::global(
    "CODEX_HOME",
    "Codex's home; `setup` installs for Codex when it exists.",
)
.with_default("`$HOME/.codex`");

/// The variables `setup` reads beyond the kit's, for the variables table.
pub const VARS: [EnvVar; 2] = [CLAUDE_CONFIG_DIR, CODEX_HOME];

/// Embedded files, each named relative to a directory, with its bytes.
type Files = &'static [(&'static str, &'static [u8])];

/// One provider's install: where it lives and what goes there.
#[derive(Clone, Debug)]
pub(super) struct Target {
    /// The provider.
    pub(super) provider: Provider,
    /// The provider's own directory; its presence says it is installed.
    pub(super) home: PathBuf,
    /// The directory every file is written under.
    pub(super) root: PathBuf,
    /// Each file, relative to `root`, with its bytes, in the order written.
    pub(super) files: Vec<(String, &'static [u8])>,
}

/// The target of `provider` under the captured environment, or `None`
/// when `HOME` is unset and nothing else names its directory.
pub(super) fn target(env: &Env, provider: Provider) -> Option<Target> {
    let home = env.home().map(Path::to_path_buf);
    let named = |var: &EnvVar| env.var(&var.name_for(crate::APP)).map(PathBuf::from);
    let (provider_home, root, prefix, extra): (PathBuf, PathBuf, &str, Files) = match provider {
        Provider::Claude => {
            let dir = named(&CLAUDE_CONFIG_DIR).or_else(|| Some(home?.join(".claude")))?;
            (dir.clone(), dir, "skills/canon", &[])
        }
        Provider::Codex => {
            let user = home?;
            let dir = named(&CODEX_HOME).unwrap_or_else(|| user.join(".codex"));
            (dir, user, ".agents/skills/canon", &[])
        }
        Provider::Antigravity => {
            let dir = home?.join(".gemini");
            (dir.clone(), dir, "config/plugins/canon", &ANTIGRAVITY)
        }
    };
    let skill = match provider {
        Provider::Antigravity => format!("{prefix}/skills/canon"),
        Provider::Claude | Provider::Codex => prefix.to_owned(),
    };
    let mut files: Vec<(String, &'static [u8])> = extra
        .iter()
        .map(|(name, bytes)| (format!("{prefix}/{name}"), *bytes))
        .collect();
    files.extend(
        SKILL
            .iter()
            .map(|(name, bytes)| (format!("{skill}/{name}"), *bytes)),
    );
    Some(Target {
        provider,
        home: provider_home,
        root,
        files,
    })
}

/// Why `provider`'s own plugin manager already holds canon there, if it
/// does: then setup leaves the provider alone, so one source installs the
/// skill. `recorded` says whether setup's receipt holds files for it.
pub(super) fn plugin_installed(target: &Target, recorded: bool) -> Option<String> {
    let home = Worktree::new(target.home.clone());
    let holds = |path: &str, needle: &str| {
        home.read(path)
            .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(needle))
    };
    let installed = match target.provider {
        Provider::Claude => holds("plugins/installed_plugins.json", "\"canon@"),
        Provider::Codex => holds("config.toml", "[plugins.\"canon@"),
        Provider::Antigravity => !recorded && home.is_dir("config/plugins/canon").unwrap_or(false),
    };
    installed.then(|| {
        format!(
            "the canon plugin is installed in {}; uninstall it there to let setup manage it",
            target.provider.title()
        )
    })
}
