//! Saves private diagnostic files with bounded retention; imports error.
//!
//! Truncated subprocess diagnostics live under `<root>/diagnostics/` as
//! owner-only (`0600`) files inside a verified private (`0700`) directory,
//! serialized on `<root>/.diagnostics.lock` (STD-03 R5, R6, R15, R29;
//! STD-05 R6–R9). Each save is recorded with its SHA-256 in
//! `<root>/.diagnostics.manifest`; retention removes only recorded files whose
//! contents still match, so a file canon did not write, or one edited since,
//! is kept and reported, never deleted (STD-03 R29).

use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use time::{OffsetDateTime, UtcOffset};

use crate::error::{Error, Result};

/// The subdirectory under the data directory that holds saved diagnostics.
pub const DIAGNOSTICS_DIR: &str = "diagnostics";

/// The most canon-written diagnostic files kept in [`DIAGNOSTICS_DIR`].
/// Older diagnostic files are pruned after each new save.
pub const DIAGNOSTIC_RETENTION: usize = 20;

/// Advisory lock file in the data directory serializing diagnostic saves and pruning.
const DIAGNOSTICS_LOCK: &str = ".diagnostics.lock";

/// The record of each file canon saved, `<name> <sha256>` per line, in the
/// data directory beside the lock, so no diagnostic name can collide with it.
const DIAGNOSTICS_MANIFEST: &str = ".diagnostics.manifest";

/// The most bytes read back from the manifest or from a file being pruned.
const READ_CAP: u64 = 4 * 1024 * 1024;

/// Filename suffix for saved diagnostic captures.
const DIAGNOSTIC_EXT: &str = ".log";

/// Maximum sequence retries within a single nanosecond and PID.
const MAX_COLLISIONS: u32 = 100;

/// Maximum length of a diagnostic source tag.
const MAX_SOURCE_LEN: usize = 32;

/// A saved diagnostic and what retention could not do after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedDiagnostic {
    /// The new file, owner-only, holding exactly the bytes given.
    pub path: PathBuf,
    /// Retention problems, one line each: a recorded file that changed since
    /// canon wrote it and was kept, unrecorded files with a diagnostic name
    /// that were kept, or a listing, removal or manifest failure. Empty when
    /// retention did everything. None of them undoes the save.
    pub cleanup: Vec<String>,
}

/// Persist `bytes` as a new private diagnostic file in `<root>/diagnostics`,
/// refusing symlinks, unsafe ancestors, foreign owners, or open modes, record
/// it in the manifest, and prune recorded files beyond
/// [`DIAGNOSTIC_RETENTION`].
pub(crate) fn save(
    root: &Path,
    lock_wait: Duration,
    source: &str,
    now: OffsetDateTime,
    bytes: &[u8],
) -> Result<SavedDiagnostic> {
    validate_source(source, root)?;
    let root_dir = private_dir(root, "open diagnostics data directory")?;
    let _lock = cw_fs::Lock::acquire(&root_dir.join(DIAGNOSTICS_LOCK), "diagnostics", lock_wait)?;
    let dir = private_dir(
        &root_dir.join(DIAGNOSTICS_DIR),
        "open diagnostics directory",
    )?;
    let stamp = timestamp_prefix(now);
    let pid = std::process::id();
    let mut saved = None;
    for seq in 0..MAX_COLLISIONS {
        let name = format!("{stamp}-{source}-{pid}-{seq:04}{DIAGNOSTIC_EXT}");
        let candidate = dir.join(&name);
        match cw_fs::create_new(&candidate, bytes) {
            Ok(()) => {
                saved = Some((name, candidate));
                break;
            }
            Err(cw_fs::Error::Io { source: err, .. })
                if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(Error::Fs(err)),
        }
    }
    let (created_name, path) = saved.ok_or_else(|| {
        Error::Fs(cw_fs::Error::Io {
            action: "allocate diagnostic filename",
            path: dir.clone(),
            source: io::Error::new(
                io::ErrorKind::AlreadyExists,
                "diagnostic filename space exhausted",
            ),
        })
    })?;
    let cleanup = retain(&root_dir, &dir, &created_name, bytes);
    Ok(SavedDiagnostic { path, cleanup })
}

/// Resolve and verify `path` as an owner-only private directory, creating it `0700` when absent.
fn private_dir(path: &Path, action: &'static str) -> Result<PathBuf> {
    cw_fs::dir::private_root(path, true)?.ok_or_else(|| {
        Error::Fs(cw_fs::Error::Io {
            action,
            path: path.to_path_buf(),
            source: io::ErrorKind::NotFound.into(),
        })
    })
}

/// Refuse any `source` tag that could escape the directory or break filename parsing.
fn validate_source(source: &str, root: &Path) -> Result<()> {
    if is_valid_source(source) {
        return Ok(());
    }
    Err(Error::Fs(cw_fs::Error::Io {
        action: "validate diagnostic source",
        path: root.to_path_buf(),
        source: io::Error::new(
            io::ErrorKind::InvalidInput,
            "diagnostic source must be a lowercase ASCII tag",
        ),
    }))
}

/// Whether `source` is a safe lowercase ASCII tag (letters, digits and internal hyphens).
fn is_valid_source(source: &str) -> bool {
    !source.is_empty()
        && source.len() <= MAX_SOURCE_LEN
        && !source.starts_with('-')
        && !source.ends_with('-')
        && source
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Fixed-width UTC timestamp prefix so lexicographical sort matches chronological order.
fn timestamp_prefix(now: OffsetDateTime) -> String {
    let utc = now.to_offset(UtcOffset::UTC);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}-{:09}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.nanosecond(),
    )
}

/// Record the fresh save, then remove the oldest recorded files past
/// [`DIAGNOSTIC_RETENTION`] whose contents still match their record. The
/// fresh file is never a candidate, whatever its timestamp. A recorded file
/// that changed is kept and dropped from the record; a file canon never
/// recorded is kept. Every problem is returned, not swallowed.
fn retain(root_dir: &Path, dir: &Path, fresh: &str, bytes: &[u8]) -> Vec<String> {
    let mut cleanup = Vec::new();
    let manifest_path = root_dir.join(DIAGNOSTICS_MANIFEST);
    let mut records = match read_manifest(&manifest_path) {
        Ok(records) => records,
        Err(problem) => {
            // An untrusted record proves no ownership: prune nothing and
            // leave it for the owner rather than overwrite it.
            cleanup.push(format!("{problem}; no older diagnostics were pruned"));
            return cleanup;
        }
    };
    records.retain(|(name, _)| name != fresh);
    let mut kept_records: Vec<(String, String)> = Vec::new();
    let excess = (records.len() + 1).saturating_sub(DIAGNOSTIC_RETENTION);
    let mut remaining_excess = excess;
    for (name, digest) in records {
        if remaining_excess == 0 {
            kept_records.push((name, digest));
            continue;
        }
        let path = dir.join(&name);
        match cw_fs::read(&path, cw_fs::Cap::bytes(READ_CAP)) {
            Ok(current) if hex_digest(&current) == digest => match cw_fs::remove(&path) {
                Ok(()) => remaining_excess -= 1,
                Err(err) => {
                    cleanup.push(format!("could not remove {name}: {err}"));
                    kept_records.push((name, digest));
                }
            },
            Ok(_) => {
                cleanup.push(format!("{name} changed since canon saved it; kept"));
                remaining_excess -= 1;
            }
            Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                remaining_excess -= 1;
            }
            Err(err) => {
                cleanup.push(format!("could not verify {name}: {err}; kept"));
                kept_records.push((name, digest));
            }
        }
    }
    kept_records.push((fresh.to_owned(), hex_digest(bytes)));
    if let Err(err) = cw_fs::write_atomic(&manifest_path, render_manifest(&kept_records).as_bytes())
    {
        cleanup.push(format!("could not update the diagnostics record: {err}"));
    }
    match cw_fs::list(dir) {
        Ok(names) => {
            let recorded: BTreeSet<&str> =
                kept_records.iter().map(|(name, _)| name.as_str()).collect();
            let unrecorded = names
                .iter()
                .filter(|name| is_diagnostic_name(name) && !recorded.contains(name.as_str()))
                .count();
            if unrecorded > 0 {
                cleanup.push(format!(
                    "{unrecorded} file(s) with a diagnostic name that canon did not record were kept"
                ));
            }
        }
        Err(err) => cleanup.push(format!("could not list the diagnostics directory: {err}")),
    }
    cleanup
}

/// The records in the manifest, oldest name first; an absent manifest is empty.
fn read_manifest(path: &Path) -> std::result::Result<Vec<(String, String)>, String> {
    let bytes = match cw_fs::read(path, cw_fs::Cap::bytes(READ_CAP)) {
        Ok(bytes) => bytes,
        Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(err) => return Err(format!("could not read the diagnostics record: {err}")),
    };
    let text =
        String::from_utf8(bytes).map_err(|_| "the diagnostics record is not UTF-8".to_owned())?;
    let mut records = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let parsed = line.split_once(' ').filter(|(name, digest)| {
            is_diagnostic_name(name)
                && digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        });
        let Some((name, digest)) = parsed else {
            return Err("the diagnostics record is malformed".to_owned());
        };
        records.push((name.to_owned(), digest.to_owned()));
    }
    records.sort();
    records.dedup_by(|later, earlier| later.0 == earlier.0);
    Ok(records)
}

/// The manifest text for `records`, one `<name> <sha256>` line each.
fn render_manifest(records: &[(String, String)]) -> String {
    let mut text = String::new();
    for (name, digest) in records {
        let _infallible = writeln!(text, "{name} {digest}");
    }
    text
}

/// Lowercase hexadecimal SHA-256 of `bytes`.
fn hex_digest(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _infallible = write!(hex, "{byte:02x}");
    }
    hex
}

/// Whether `name` matches canon's own diagnostic file naming scheme.
fn is_diagnostic_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(DIAGNOSTIC_EXT) else {
        return false;
    };
    let bytes = stem.as_bytes();
    if bytes.len() <= 27
        || bytes[8] != b'T'
        || bytes[15] != b'-'
        || bytes[25] != b'Z'
        || bytes[26] != b'-'
    {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    if !digits(0..8) || !digits(9..15) || !digits(16..25) {
        return false;
    }
    let rest = &stem[27..];
    let Some((before_seq, seq)) = rest.rsplit_once('-') else {
        return false;
    };
    if seq.len() != 4 || !seq.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let Some((source, pid)) = before_seq.rsplit_once('-') else {
        return false;
    };
    !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()) && is_valid_source(source)
}
