//! The scribe relay's local list and pickup spool.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

use super::scribe::{AUTHOR, Listing, TAG};
use crate::worktree::{Error as WorktreeError, Mode, Worktree};

const FORMAT: u64 = 1;

const MAX_AGE: Duration = Duration::minutes(10);

const MANIFEST: &str = "relay.json";

const LIST: &str = "lists/standard.json";

const OUTBOX: &str = "outbox";

const SENT: &str = "sent";

/// Separates pickup notes created in the same process and clock tick.
static NOTE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Why a relay spool operation failed.
#[derive(Debug, thiserror::Error)]
pub enum RelayError {
    /// A spool path could not be accessed.
    #[error("spool {}: {source}", root.display())]
    Access {
        /// The configured spool root.
        root: PathBuf,
        /// The failed filesystem operation.
        source: WorktreeError,
    },
    /// A spool file did not hold the expected JSON.
    #[error("{path}: {source}")]
    Json {
        /// The file in the spool.
        path: String,
        /// The JSON error.
        source: serde_json::Error,
    },
    /// A spool file could be read but could not be used.
    #[error("{path}: {detail}")]
    Invalid {
        /// The file in the spool.
        path: &'static str,
        /// Why it was refused.
        detail: &'static str,
    },
    /// The list was pulled longer ago than the relay's freshness limit, so the
    /// relay has published no fresh list. An expected state while the relay's
    /// host is off; a live relay whose publishing has stalled looks the same,
    /// so surfaces tell it apart from a spool that is broken.
    #[error("{LIST}: the snapshot is {} old, past the {} limit", span(*age), span(MAX_AGE))]
    Stale {
        /// How long ago the list was pulled.
        age: Duration,
    },
}

#[derive(Deserialize)]
struct Manifest {
    format: u64,
}

#[derive(Deserialize)]
struct Snapshot {
    format: u64,
    tag: String,
    pulled_at: String,
    answer: Listing,
}

#[derive(Deserialize)]
struct Pickup {
    entry: String,
}

/// Reads and writes only the configured spool.
pub(super) struct Relay(Worktree);

impl Relay {
    pub(super) fn new(root: PathBuf) -> Self {
        Self(Worktree::new(root))
    }

    pub(super) fn listing(&self, now: OffsetDateTime) -> Result<Listing, RelayError> {
        let manifest: Manifest = self.read(MANIFEST)?;
        check_format(MANIFEST, manifest.format)?;
        // The relay moves notes outbox -> sent, publishes the list, then clears sent.
        // Read in that order so a moving note is seen in a directory or the new list.
        let mut picked_up = BTreeSet::new();
        self.read_pickups(OUTBOX, &mut picked_up)?;
        self.read_pickups(SENT, &mut picked_up)?;
        let snapshot: Snapshot = self.read(LIST)?;
        check_format(LIST, snapshot.format)?;
        if snapshot.tag != TAG {
            return Err(invalid_list("the snapshot must name the standard tag"));
        }
        if snapshot.answer.truncated {
            return Err(invalid_list("the entry list was cut short"));
        }
        let pulled = OffsetDateTime::parse(&snapshot.pulled_at, &Rfc3339)
            .map_err(|_| invalid_list("pulled_at must be an RFC 3339 timestamp"))?;
        if snapshot
            .answer
            .entries
            .iter()
            .any(|entry| entry.status.is_none())
        {
            return Err(invalid_list("an entry has no status"));
        }
        if now - pulled > MAX_AGE {
            return Err(RelayError::Stale { age: now - pulled });
        }
        let mut listing = snapshot.answer;
        listing.entries.retain(|entry| {
            entry.status.as_deref() == Some("active") && !picked_up.contains(&entry.id)
        });
        Ok(listing)
    }

    pub(super) fn pickup(&self, entry: &str, now: OffsetDateTime) -> Result<(), RelayError> {
        let sequence = NOTE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = format!(
            "{OUTBOX}/{:020}-canon-{}-{sequence:020}.json",
            now.unix_timestamp_nanos(),
            std::process::id(),
        );
        let note = serde_json::json!({
            "format": FORMAT, "entry": entry, "author": AUTHOR, "result": null, "rejected": false,
        });
        self.0
            .create_closed_dir(OUTBOX)
            .map_err(|err| self.access(err))?;
        self.0
            .create(&path, note.to_string().as_bytes(), Mode::Private)
            .map_err(|err| self.access(err))
    }

    fn read_pickups(
        &self,
        folder: &str,
        picked_up: &mut BTreeSet<String>,
    ) -> Result<(), RelayError> {
        let names = match self.0.names(folder) {
            Ok(names) => names,
            Err(WorktreeError::NotFound { .. }) => return Ok(()),
            Err(err) => return Err(self.access(err)),
        };
        for name in names
            .iter()
            .filter(|name| name.ends_with(".json") && !name.starts_with('.'))
        {
            let path = format!("{folder}/{name}");
            match self.read::<Pickup>(&path) {
                Ok(note) => {
                    picked_up.insert(note.entry);
                }
                Err(RelayError::Access {
                    source: WorktreeError::NotFound { .. },
                    ..
                }) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn read<T: DeserializeOwned>(&self, path: &str) -> Result<T, RelayError> {
        let bytes = self.0.read(path).map_err(|err| self.access(err))?;
        serde_json::from_slice(&bytes).map_err(|source| RelayError::Json {
            path: path.to_owned(),
            source,
        })
    }

    fn access(&self, source: WorktreeError) -> RelayError {
        RelayError::Access {
            root: self.0.root().to_path_buf(),
            source,
        }
    }
}

fn check_format(path: &'static str, format: u64) -> Result<(), RelayError> {
    if format != FORMAT {
        return Err(RelayError::Invalid {
            path,
            detail: "expected relay format 1",
        });
    }
    Ok(())
}

fn invalid_list(detail: &'static str) -> RelayError {
    RelayError::Invalid { path: LIST, detail }
}

/// `span` as `1d 2h 3m` or `45s`: its largest units, whole, down to the minute.
fn span(length: Duration) -> String {
    let seconds = length.whole_seconds().max(0);
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3_600,
        seconds % 3_600 / 60,
    );
    let parts: Vec<String> = [(days, 'd'), (hours, 'h'), (minutes, 'm')]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count}{unit}"))
        .collect();
    if parts.is_empty() {
        format!("{seconds}s")
    } else {
        parts.join(" ")
    }
}
