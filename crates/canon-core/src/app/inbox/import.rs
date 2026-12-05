//! `canon inbox import --from scribe`: file each new scribe `standard`
//! entry once, as a correction, and note the pickup on the entry (design
//! §12.2).
//!
//! An entry is new while no consumer has picked it up. It is filed, then
//! its pickup is noted under the author `canon`; an item already holding
//! its source (`scribe:<entry id>`) is not filed again, only noted, so a
//! run that stopped between the two never files an entry twice.

use super::backend::Inbox;
use super::file::{canon_of, filed};
use super::scribe::{self, Listing};
use super::{Deferred, Error, Filed, Imported, Linked, Outcome, Skipped};
use crate::composition::Ctx;
use crate::script::{CALL_VARS, Call, CallError, Why};
use canon_store::contract::ItemId;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one scribe call may run.
const SCRIBE_DEADLINE: Duration = Duration::from_secs(60);

/// The variable scribe reads its store from, passed through beside
/// `PATH` and `HOME`.
const SCRIBE_ROOT: &str = "SCRIBE_ROOT";

/// Where the entries come from: the scribe program and, when given, its
/// store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scribe {
    /// The program, found on `PATH` unless a path.
    pub program: String,
    /// Its data directory; `None` leaves it to scribe (`SCRIBE_ROOT`, else
    /// its default).
    pub root: Option<PathBuf>,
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
    let call = call(ctx, scribe)?;
    let answer = call
        .run(
            &args(&["entry", "list", "--tag", scribe::TAG, "--status", "active"]),
            &[],
        )
        .map_err(Error::Scribe)?;
    let listing: Listing =
        serde_json::from_slice(&answer).map_err(|err| malformed(&call, &err.to_string()))?;
    if listing.truncated {
        return Err(malformed(&call, "the entry list was cut short"));
    }
    let inbox = Inbox::open(ctx.state())?;
    let mut known = sources(&inbox)?;
    let mut imported = Imported {
        canon: canon.clone(),
        filed: Vec::new(),
        already: Vec::new(),
        skipped: Vec::new(),
        deferred: Vec::new(),
        path: inbox.path(),
    };
    for entry in listing.entries.iter().filter(|entry| !entry.picked_up()) {
        if let Some(id) = known.get(&entry.source()).cloned() {
            imported.already.push(Linked {
                entry: entry.id.clone(),
                id,
                unnoted: pickup(&call, &entry.id),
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
        let new = match scribe::correction(entry, &canon, dir) {
            Ok(new) => new,
            Err(reason) => {
                imported.skipped.push(Skipped {
                    entry: entry.id.clone(),
                    reason,
                });
                continue;
            }
        };
        let item = match filed(ctx, &inbox, new, &canon) {
            Ok(item) => item,
            // The entry's own fields are refused; the next is read.
            Err(Error::Invalid(reason)) => {
                imported.skipped.push(Skipped {
                    entry: entry.id.clone(),
                    reason,
                });
                continue;
            }
            Err(err) => return Err(err),
        };
        known.insert(entry.source(), item.id.clone());
        let unnoted = pickup(&call, &entry.id);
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
        "scribe entries imported"
    );
    Ok(Outcome::Imported(imported))
}

/// The scribe program, its store when named, and only the variables it
/// needs.
fn call(ctx: &Ctx<'_>, scribe: &Scribe) -> Result<Call, Error> {
    if scribe.program.is_empty() {
        return Err(Error::Invalid(String::from(
            "the scribe program is empty: name it, or leave the default",
        )));
    }
    let vars = ctx.state().vars(CALL_VARS.into_iter().chain([SCRIBE_ROOT]));
    let call = Call::new(vec![scribe.program.clone()], SCRIBE_DEADLINE, vars)
        .ok_or_else(|| Error::Invalid(String::from("the scribe program is empty")))?;
    Ok(match &scribe.root {
        Some(root) => {
            let mut arg = OsString::from("--root=");
            arg.push(root);
            call.with_arg(arg)
        }
        None => call,
    })
}

/// Note the pickup of `entry` under canon's author; why not, when it fails.
fn pickup(call: &Call, entry: &str) -> Option<String> {
    let noted = call.run(
        &args(&["entry", "pickup", entry, "--author", scribe::AUTHOR]),
        &[],
    );
    match noted {
        Ok(_) => {
            tracing::debug!(entry, "scribe pickup noted");
            None
        }
        Err(err) => {
            tracing::warn!(entry, error = %err, "scribe pickup not noted");
            Some(err.to_string())
        }
    }
}

/// The ids of the items already filed from scribe, by their source. A bad
/// row's source cannot be read, so while any is held the import refuses:
/// it could file that row's entry again.
fn sources(inbox: &Inbox<'_>) -> Result<BTreeMap<String, ItemId>, Error> {
    let (items, bad): (Vec<_>, Vec<_>) = inbox.all()?.into_iter().partition(Result::is_ok);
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
