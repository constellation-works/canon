//! Saves private diagnostic files with bounded retention; imports error.
//!
//! Truncated subprocess diagnostics live under `<root>/diagnostics/` as
//! owner-only (`0600`) files inside a verified private (`0700`) directory,
//! serialized on `<root>/.diagnostics.lock` (STD-03 R5, R6, R15, R29;
//! STD-05 R6–R9).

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

/// Filename suffix for saved diagnostic captures.
const DIAGNOSTIC_EXT: &str = ".log";

/// Maximum sequence retries within a single nanosecond and PID.
const MAX_COLLISIONS: u32 = 100;

/// Maximum length of a diagnostic source tag.
const MAX_SOURCE_LEN: usize = 32;

/// Persist `bytes` as a new private diagnostic file in `<root>/diagnostics`,
/// refusing symlinks, unsafe ancestors, foreign owners, or open modes, and
/// pruning canon-written diagnostic files beyond [`DIAGNOSTIC_RETENTION`].
pub(crate) fn save(
    root: &Path,
    lock_wait: Duration,
    source: &str,
    now: OffsetDateTime,
    bytes: &[u8],
) -> Result<PathBuf> {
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
    prune(&dir, &created_name);
    Ok(path)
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

/// Remove the oldest canon-written diagnostic files past [`DIAGNOSTIC_RETENTION`],
/// leaving `keep_name` and any unrelated files intact.
fn prune(dir: &Path, keep_name: &str) {
    let Ok(names) = cw_fs::list(dir) else {
        return;
    };
    let managed: Vec<String> = names
        .into_iter()
        .filter(|name| is_diagnostic_name(name))
        .collect();
    if managed.len() <= DIAGNOSTIC_RETENTION {
        return;
    }
    let excess = managed.len() - DIAGNOSTIC_RETENTION;
    for old in managed.into_iter().take(excess) {
        if old == keep_name {
            continue;
        }
        let _ = cw_fs::remove(&dir.join(old));
    }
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
