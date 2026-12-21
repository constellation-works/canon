//! Where each provider keeps what `canon setup` installs: its home, the
//! directory files are written under, and the files, read from the captured
//! environment. User scope, as formation's `init` writes.

use cw_app::{Env, EnvVar};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::Provider;
use super::payload::{ANTIGRAVITY, SKILL};
use crate::worktree::Worktree;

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
    /// Each directory that, when it exists, must be a directory nobody else
    /// may write to: the home, the root and the directories between.
    pub(super) guarded: Vec<PathBuf>,
    /// Each file, relative to `root`, with its bytes, in the order written.
    pub(super) files: Vec<(String, &'static [u8])>,
}

/// The target of `provider` under the captured environment, or `None`
/// when `HOME` is unset and nothing else names its directory.
pub(super) fn target(env: &Env, provider: Provider) -> Option<Target> {
    let home = env.home().map(Path::to_path_buf);
    let named = |var: &EnvVar| env.var(&var.name_for(crate::APP)).map(PathBuf::from);
    let (provider_home, root, extra): (PathBuf, PathBuf, Files) = match provider {
        Provider::Claude => {
            let dir = named(&CLAUDE_CONFIG_DIR).or_else(|| Some(home?.join(".claude")))?;
            (dir.clone(), dir, &[])
        }
        Provider::Codex => {
            let user = home?;
            let dir = named(&CODEX_HOME).unwrap_or_else(|| user.join(".codex"));
            let skills = user.join(".agents").join("skills");
            (dir, skills, &[])
        }
        Provider::Antigravity => {
            let dir = home?.join(".gemini");
            (dir.clone(), dir, &ANTIGRAVITY)
        }
    };
    let mut guarded = match provider {
        Provider::Codex => vec![provider_home.clone()],
        Provider::Claude | Provider::Antigravity => Vec::new(),
    };
    guarded.extend(guarded_chain(provider, &root));
    let prefix = own_dir(provider);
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
        guarded,
        files,
    })
}

/// Guard the current target's full chain, or the recorded historical root's
/// provider directory chain.
pub(super) fn removal_guarded(env: &Env, provider: Provider, root: &Path) -> Vec<PathBuf> {
    target(env, provider)
        .filter(|target| target.root == root)
        .map_or_else(|| guarded_chain(provider, root), |target| target.guarded)
}

/// The directory chain that must stay private when installing or removing
/// `provider` at `root`.
fn guarded_chain(provider: Provider, root: &Path) -> Vec<PathBuf> {
    match provider {
        Provider::Claude => vec![root.to_path_buf(), root.join("skills")],
        Provider::Codex => {
            if root.file_name() == Some(OsStr::new("skills"))
                && let Some(agents) = root.parent()
                && agents.file_name() == Some(OsStr::new(".agents"))
                && let Some(user) = agents.parent()
                && !user.as_os_str().is_empty()
            {
                vec![user.to_path_buf(), agents.to_path_buf(), root.to_path_buf()]
            } else {
                vec![root.to_path_buf()]
            }
        }
        Provider::Antigravity => {
            let config = root.join("config");
            let plugins = config.join("plugins");
            vec![root.to_path_buf(), config, plugins]
        }
    }
}

/// The directory under a provider's root that holds only what setup
/// installs: removal prunes empty directories up to it, never above.
pub(super) fn own_dir(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "skills/canon",
        Provider::Codex => "canon",
        Provider::Antigravity => "config/plugins/canon",
    }
}

/// Why `provider`'s own plugin manager already holds canon there, if it
/// does: then setup leaves the provider alone, so one source installs the
/// skill. `recorded` says whether setup's receipt holds files for it.
pub(super) fn plugin_installed(target: &Target, recorded: bool) -> Option<String> {
    let home = Worktree::new(target.home.clone());
    let read = |path: &str| home.read(path).unwrap_or_default();
    let installed = match target.provider {
        Provider::Claude => claude_holds(&read("plugins/installed_plugins.json")),
        Provider::Codex => codex_holds(&String::from_utf8_lossy(&read("config.toml"))),
        Provider::Antigravity => !recorded && home.is_dir("config/plugins/canon").unwrap_or(false),
    };
    installed.then(|| {
        format!(
            "the canon plugin is installed in {}; uninstall it there to let setup manage it",
            target.provider.title()
        )
    })
}

/// Whether a plugin id, `<name>@<marketplace>`, names canon.
fn is_canon(id: &str) -> bool {
    id.split_once('@').map_or(id, |(name, _)| name) == "canon"
}

/// Whether Claude Code's `installed_plugins.json` holds canon among the
/// keys of its `plugins` object.
pub(super) fn claude_holds(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes).is_ok_and(|value| {
        value
            .get("plugins")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|plugins| plugins.keys().any(|id| is_canon(id)))
    })
}

/// Whether Codex's `config.toml` holds canon in its plugins: a
/// `[plugins."<id>"]` table or one beneath it, or an inline `"<id>" = …`
/// key under `[plugins]`.
pub(super) fn codex_holds(text: &str) -> bool {
    let mut in_plugins = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_plugins = line.strip_prefix('[').is_some_and(|rest| {
                rest.split_once(']')
                    .is_some_and(|(header, _)| header.trim() == "plugins")
            });
            let table = line
                .strip_prefix("[plugins.\"")
                .and_then(|rest| rest.split_once('"'))
                .is_some_and(|(id, tail)| {
                    let tail = tail.trim_start();
                    (tail.starts_with(']') || tail.starts_with('.')) && is_canon(id)
                });
            if table {
                return true;
            }
            continue;
        }
        let inline = line
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
            .is_some_and(|(id, tail)| tail.trim_start().starts_with('=') && is_canon(id));
        if in_plugins && inline {
            return true;
        }
    }
    false
}
