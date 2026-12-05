//! `SHA256SUMS`: the digest of every other vendored file, in the form
//! `sha256sum -c` and `shasum -a 256 -c` read, sorted by path bytes.

use crate::format::Tree;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;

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

/// The path and lowercase digest of each well-formed line of a
/// `SHA256SUMS`: 64 hex digits, a space, then a space or `*` (binary mode),
/// then the path. A line of another shape lists nothing.
pub(super) fn parse(text: &str) -> BTreeMap<String, String> {
    let mut listed = BTreeMap::new();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let (Some(hex), Some(rest)) = (line.get(..64), line.get(64..)) else {
            continue;
        };
        let path = rest.strip_prefix("  ").or_else(|| rest.strip_prefix(" *"));
        if let Some(path) = path.filter(|path| !path.is_empty())
            && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            listed.insert(path.to_owned(), hex.to_ascii_lowercase());
        }
    }
    listed
}
