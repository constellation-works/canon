//! The `setup` payload and its human view: one row per file, by provider.

use cw_cli::{Cell, Column, Table};
use serde::Serialize;

/// What setup did, as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SetupPayload {
    /// `install` or `remove`.
    pub(crate) action: String,
    /// One entry per provider considered.
    pub(crate) providers: Vec<SetupProvider>,
    /// What is left for the user to do, one command or step per entry.
    pub(crate) next: Vec<String>,
}

/// One provider's part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SetupProvider {
    /// `claude`, `codex` or `antigravity`.
    pub(crate) provider: String,
    /// The directory its files are under.
    pub(crate) root: String,
    /// `installed`, `removed` or `skipped`.
    pub(crate) state: String,
    /// Why it was skipped; `null` otherwise.
    pub(crate) reason: Option<String>,
    /// Each file, in the order handled.
    pub(crate) files: Vec<SetupFile>,
}

/// One file's part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SetupFile {
    /// The file, relative to the provider's root.
    pub(crate) path: String,
    /// `created`, `unchanged`, `updated`, `removed`, `absent` or
    /// `preserved`.
    pub(crate) status: String,
    /// Why it was preserved; `null` otherwise.
    pub(crate) reason: Option<String>,
}

/// One row per file, and one per skipped provider: `PROVIDER`, `STATUS`,
/// `PATH`, `REASON`.
pub(super) fn to_table(setup: &SetupPayload) -> Table {
    let mut table = Table::new([
        Column::new("PROVIDER"),
        Column::new("STATUS"),
        Column::new("PATH").truncatable(),
        Column::new("REASON").truncatable(),
    ]);
    for provider in &setup.providers {
        if provider.files.is_empty() || provider.reason.is_some() {
            table.push([
                Cell::new(provider.provider.clone()),
                Cell::new(provider.state.clone()),
                Cell::new(provider.root.clone()),
                Cell::new(provider.reason.clone().unwrap_or_default()),
            ]);
        }
        for file in &provider.files {
            table.push([
                Cell::new(provider.provider.clone()),
                Cell::new(file.status.clone()),
                Cell::new(file.path.clone()),
                Cell::new(file.reason.clone().unwrap_or_default()),
            ]);
        }
    }
    table
}
