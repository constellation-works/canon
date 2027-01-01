//! `canon inbox import --from scribe`: file each new scribe `standard`
//! entry once, as a correction, and note the pickup on the entry (design
//! §12.2).
//!
//! An entry is new while no consumer has picked it up. It is filed, then
//! its pickup is noted under the author `canon`; an item already holding
//! its source (`scribe:<entry id>`) is not filed again, only noted or
//! queued, so a run that stopped between the two never files an entry twice.
//!
//! An entry that is refused, by its own fields or by the command backend, is
//! skipped and the next is read. Any other failure to file one stops the
//! import, which reports what it did and the entry it stopped at.

use canon_store::Stored;
use canon_store::contract::ItemId;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::backend::{Access, BackendError, Inbox, Rows};
use super::file::{canon_of, filed};
use super::relay::{Relay, RelayError};
use super::scribe::{self, Listing};
use super::{Deferred, Error, Filed, Imported, Linked, Outcome, Skipped, Stopped, Unnoted};
use crate::composition::Ctx;
use crate::redact::Redactor;
use crate::script::{CALL_VARS, Call, CallError, DiagnosticSource, Diagnostics, Why};
use crate::worktree::Error as WorktreeError;

/// How long one scribe call may run.
const SCRIBE_DEADLINE: Duration = Duration::from_secs(60);

/// The variable scribe reads its store from, passed through beside
/// `PATH` and `HOME`.
const SCRIBE_ROOT: &str = "SCRIBE_ROOT";

/// Where the entries come from and where pickups are noted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scribe {
    /// Scribe runs locally.
    Cli {
        /// The program, found on `PATH` unless a path.
        program: String,
        /// Its store. `None` leaves it to scribe (`SCRIBE_ROOT`, else its default).
        root: Option<PathBuf>,
    },
    /// A relay mirrors the entries from another host.
    Relay {
        /// The local relay spool.
        root: PathBuf,
    },
}

/// Read the new entries, then file and note each one in turn.
pub(super) fn import(
    ctx: &Ctx<'_>,
    scribe: &Scribe,
    canon: Option<String>,
    dir: &Path,
) -> Result<Outcome, Error> {
    let canon = match canon {
        Some(canon) => canon,
        None => canon_of(dir)?.ok_or_else(|| Error::CanonUnknown {
            dir: dir.to_path_buf(),
        })?,
    };
    match scribe {
        Scribe::Cli { program, root } => {
            let call = call(ctx, program, root.as_deref())?;
            let listing = cli_listing(&call)?;
            file_entries(ctx, canon, dir, &listing, |entry| cli_pickup(&call, entry))
        }
        Scribe::Relay { root } => {
            let relay = Relay::new(root.clone());
            let listing = relay.listing(ctx.now())?;
            file_entries(ctx, canon, dir, &listing, |entry| {
                relay
                    .pickup(entry, ctx.now())
                    .map_err(|err| relay_unnoted(&err))
            })
        }
    }
}

fn cli_listing(call: &Call) -> Result<Listing, Error> {
    let answer = call
        .run(
            &args(&["entry", "list", "--tag", scribe::TAG, "--status", "active"]),
            &[],
        )
        .map_err(Error::Scribe)?;
    let listing: Listing =
        serde_json::from_slice(&answer).map_err(|err| malformed(call, &err.to_string()))?;
    if listing.truncated {
        return Err(malformed(call, "the entry list was cut short"));
    }
    Ok(listing)
}

fn file_entries(
    ctx: &Ctx<'_>,
    canon: String,
    dir: &Path,
    listing: &Listing,
    note: impl Fn(&str) -> Result<(), Unnoted>,
) -> Result<Outcome, Error> {
    let inbox = Inbox::open(ctx.state(), Access::Write)?;
    let Rows {
        stored,
        closed_gaps,
    } = inbox.rows()?;
    let mut known = sources(stored, &inbox)?;
    let mut imported = Imported {
        canon,
        filed: Vec::new(),
        already: Vec::new(),
        skipped: Vec::new(),
        deferred: Vec::new(),
        bad: closed_gaps,
        path: inbox.path(),
    };
    let pickup = |entry: &str| match note(entry) {
        Ok(()) => {
            tracing::debug!(entry, "scribe pickup noted");
            None
        }
        Err(issue) => {
            match &issue {
                Unnoted::NotNoted(why) => {
                    tracing::warn!(entry, error = %why, "scribe pickup not noted");
                }
                Unnoted::OutcomeUnknown(why) => {
                    tracing::warn!(entry, error = %why, "scribe pickup outcome unknown");
                }
            }
            Some(issue)
        }
    };
    for entry in listing.entries.iter().filter(|entry| !entry.picked_up()) {
        if let Some(id) = known.get(&entry.source()).cloned() {
            imported.already.push(Linked {
                entry: entry.id.clone(),
                id,
                unnoted: pickup(&entry.id),
            });
            continue;
        }
        // The owner can still cancel it: scribe refuses its pickup, and a
        // later run files it once the window has passed.
        if let Some(until) = entry.cancellable() {
            imported.deferred.push(Deferred {
                entry: entry.id.clone(),
                until,
            });
            continue;
        }
        let new = match scribe::correction(entry, &imported.canon, dir) {
            Ok(new) => new,
            Err(reason) => {
                imported.skipped.push(Skipped {
                    entry: entry.id.clone(),
                    reason,
                });
                continue;
            }
        };
        let item = match filed(ctx, &inbox, new, &imported.canon) {
            Ok(item) => item,
            // The entry's own fields are refused; the next is read.
            Err(Error::Invalid(reason)) => {
                imported.skipped.push(Skipped {
                    entry: entry.id.clone(),
                    reason,
                });
                continue;
            }
            // The backend answered, and refused this item (STD-02 R32).
            Err(err @ Error::Backend(BackendError::Refused { .. })) => {
                tracing::warn!(entry = %entry.id, error = %err, "scribe entry refused");
                imported.skipped.push(Skipped {
                    entry: entry.id.clone(),
                    reason: err.to_string(),
                });
                continue;
            }
            // The inbox failed, or may or may not have stored the item: no
            // further entry is sent to it.
            Err(cause) => {
                tracing::warn!(
                    entry = %entry.id,
                    filed = imported.filed.len(),
                    error = %cause,
                    "scribe import stopped"
                );
                return Err(Error::ImportStopped(Box::new(Stopped {
                    imported,
                    entry: entry.id.clone(),
                    cause,
                })));
            }
        };
        known.insert(entry.source(), item.id.clone());
        let unnoted = pickup(&entry.id);
        imported.filed.push(Filed {
            entry: entry.id.clone(),
            item,
            unnoted,
        });
    }
    tracing::info!(
        filed = imported.filed.len(),
        already = imported.already.len(),
        skipped = imported.skipped.len(),
        deferred = imported.deferred.len(),
        bad = imported.bad.len(),
        "scribe entries imported"
    );
    Ok(Outcome::Imported(imported))
}

/// The scribe program, its store when named, and only the variables it
/// needs.
fn call(ctx: &Ctx<'_>, program: &str, root: Option<&Path>) -> Result<Call, Error> {
    if program.is_empty() {
        return Err(Error::Invalid(String::from(
            "the scribe program is empty: name it, or leave the default",
        )));
    }
    let state = ctx.state();
    let vars = state.vars(CALL_VARS.into_iter().chain([SCRIBE_ROOT]));
    let diagnostics = Diagnostics::new(
        DiagnosticSource::Scribe,
        state.store().clone(),
        Redactor::from_env(state.env()),
    );
    let call = Call::new(vec![program.to_owned()], SCRIBE_DEADLINE, vars, diagnostics)
        .ok_or_else(|| Error::Invalid(String::from("the scribe program is empty")))?;
    Ok(match root {
        Some(root) => {
            let mut arg = OsString::from("--root=");
            arg.push(root);
            call.with_arg(arg)
        }
        None => call,
    })
}

/// Why a relay pickup did not reach the spool. A write that linked its note
/// and then failed, whose undo also failed, may have left the note in
/// `outbox/`, so its outcome is unknown (STD-03 R31). Any other failure left
/// no note of this call in the spool.
pub(super) fn relay_unnoted(err: &RelayError) -> Unnoted {
    if matches!(
        err,
        RelayError::Access {
            source: WorktreeError::Undo { .. },
            ..
        }
    ) {
        Unnoted::OutcomeUnknown(format!(
            "outcome unknown, the spool may or may not have queued the pickup note: {err}; \
             a later import queues it again only if the spool does not hold it"
        ))
    } else {
        Unnoted::NotNoted(err.to_string())
    }
}

/// Note the pickup of `entry` under canon's author. A deadline stop or a
/// reply that cannot be read leaves it unknown whether scribe noted it
/// (STD-03 R31): the next import lists the entry again if it did not, and
/// not at all if it did, so the pickup is safe to retry.
pub(super) fn cli_pickup(call: &Call, entry: &str) -> Result<(), Unnoted> {
    let result = call
        .run(
            &args(&["entry", "pickup", entry, "--author", scribe::AUTHOR]),
            &[],
        )
        .and_then(|answer| {
            serde_json::from_slice::<serde_json::Value>(&answer)
                .map(drop)
                .map_err(|err| CallError {
                    program: call.program().to_owned(),
                    why: Why::Malformed(err.to_string()),
                })
        });
    result.map_err(|err| {
        if err.reply_lost() {
            Unnoted::OutcomeUnknown(format!(
                "outcome unknown, scribe may or may not have noted the pickup: {err}; \
                 the next import notes it again unless scribe already did"
            ))
        } else {
            Unnoted::NotNoted(err.to_string())
        }
    })
}

/// The ids of the items already filed from scribe, by their source. A bad
/// row's source cannot be read, so while `stored` holds any the import
/// refuses: it could file that row's entry again. The closed gaps, which
/// name no source, are not in `stored`.
fn sources(stored: Vec<Stored>, inbox: &Inbox<'_>) -> Result<BTreeMap<String, ItemId>, Error> {
    let (items, bad): (Vec<_>, Vec<_>) = stored.into_iter().partition(Result::is_ok);
    if !bad.is_empty() {
        return Err(Error::ImportBlocked {
            count: bad.len(),
            path: inbox.path(),
        });
    }
    Ok(items
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(|item| {
            let source = item.said.as_ref()?.source.as_str();
            source
                .starts_with(scribe::SOURCE)
                .then(|| (source.to_owned(), item.id))
        })
        .collect())
}

/// `words` as arguments, with `--json` last.
fn args(words: &[&str]) -> Vec<String> {
    words
        .iter()
        .copied()
        .chain(["--json"])
        .map(str::to_owned)
        .collect()
}

/// Scribe answered with something the import cannot read.
fn malformed(call: &Call, detail: &str) -> Error {
    Error::Scribe(CallError {
        program: call.program().to_owned(),
        why: Why::Malformed(detail.to_owned()),
    })
}
