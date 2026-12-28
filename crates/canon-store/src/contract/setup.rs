//! The receipt of `canon setup`: one [`Installed`] file per row.

use serde::{Deserialize, Serialize};

/// A file `canon setup` wrote for a provider, as the receipt records it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    /// The provider it was written for: `claude`, `codex` or `antigravity`.
    pub provider: String,
    /// The provider's directory it was written under, absolute.
    pub root: String,
    /// The file, relative to `root`, `/`-separated.
    pub path: String,
    /// The SHA-256 of the bytes written, as 64 lowercase hex digits.
    pub digest: String,
    /// The version of canon that wrote it.
    pub version: String,
}

/// One provider's unpublished setup operation.
#[derive(Clone, Debug)]
pub struct PendingSetup {
    /// Provider whose receipts are hidden until publication.
    pub provider: String,
    /// Complete serialized decision, including its provider.
    pub decision: String,
    /// SHA-256 of the serialized decision.
    pub digest: String,
}
