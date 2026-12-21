//! `SHA256SUMS`: the digest of every other vendored file, in the form
//! `sha256sum -c` and `shasum -a 256 -c` read, sorted by path bytes.

use sha2::{Digest as _, Sha256};
use std::fmt::Write as _;

use crate::format::Tree;

/// One line of a `SHA256SUMS`, as `check.sh` reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    /// The path it lists: what follows a leading run of hex digits, a
    /// space, then a space or `*`, or the whole line without that prefix,
    /// as the script's `awk` takes it.
    pub(super) path: String,
    /// The lowercase digest `sha256sum -c` verifies; `None` for a line it
    /// skips as improperly formatted (not 64 hex digits), which lists the
    /// path without verifying it.
    pub(super) digest: Option<String>,
}

/// The lines for every file in `files`, `<hex>  <path>`.
pub(super) fn text(files: &Tree) -> String {
    let mut out = String::new();
    for (path, file) in &files.files {
        out.push_str(&digest(&file.bytes));
        out.push_str("  ");
        out.push_str(path);
        out.push('\n');
    }
    out
}

/// The lowercase hex SHA-256 of `bytes`.
pub(super) fn digest(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _infallible = write!(out, "{byte:02x}");
    }
    out
}

/// Every non-empty line of a `SHA256SUMS`, in order, duplicates kept, so
/// each is verified as `sha256sum -c` does. A trailing `\r` is dropped,
/// which the script's `awk` does not do: a copy with CRLF line endings
/// fails `check.sh` as unlisted files but reads as listed here.
pub(super) fn parse(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let hex_len = line.bytes().take_while(u8::is_ascii_hexdigit).count();
        let rest = line
            .get(hex_len..)
            .filter(|_| hex_len > 0)
            .and_then(|rest| rest.strip_prefix("  ").or_else(|| rest.strip_prefix(" *")));
        let Some(path) = rest else {
            lines.push(Line {
                path: line.to_owned(),
                digest: None,
            });
            continue;
        };
        let digest = line
            .get(..hex_len)
            .filter(|hex| hex.len() == 64 && !path.is_empty())
            .map(str::to_ascii_lowercase);
        lines.push(Line {
            path: path.to_owned(),
            digest,
        });
    }
    lines
}
