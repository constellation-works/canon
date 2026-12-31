//! The change an `amend` or an `inbox draft` reads, and a written change as
//! a payload, which `amend` and `amend --item` (through the inbox) share.

use canon_core::Error;
use canon_core::app::amend::{Amended, Input};
use canon_core::contract::ItemId;
use serde_json::Value;
use std::io::Read as _;
use std::path::PathBuf;

use crate::error::usage_error;
use crate::output::{AmendPayload, Output, Payload};

/// Where the change comes from: a file, standard input for `-`, or the
/// tool's inline object.
pub(super) fn input(file: Option<PathBuf>, change: Option<Value>) -> Result<Input, Error> {
    match (file, change) {
        (_, Some(value)) => Ok(Input::Json(value.to_string().into_bytes())),
        (Some(path), None) if path.as_os_str() == "-" => {
            let cap = canon_core::worktree::FILE_CAP;
            let mut bytes = Vec::new();
            std::io::stdin()
                .take(cap + 1)
                .read_to_end(&mut bytes)
                .map_err(|err| {
                    usage_error(&format!(
                        "cannot read the change from standard input: {err}"
                    ))
                })?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > cap {
                return Err(Error::from(canon_core::worktree::Error::TooLarge {
                    path: String::from("-"),
                }));
            }
            Ok(Input::Json(bytes))
        }
        (Some(path), None) => Ok(Input::File(path)),
        (None, None) => Err(usage_error(
            "pass the change: --input <FILE>, or - for standard input",
        )),
    }
}

/// A written change as the payload every output mode renders: what was
/// written, with a notice (STD-01 R30) naming the inbox item it came from,
/// if any, and a warning per budget passed.
pub(super) fn written(amended: &Amended, item: Option<ItemId>) -> Output {
    let payload = AmendPayload::from(amended);
    let version = if payload.pending {
        format!("v{} (joins the uncommitted version)", payload.to_version)
    } else if payload.from_version == payload.to_version {
        format!("v{} (unchanged)", payload.to_version)
    } else {
        format!("v{} to v{}", payload.from_version, payload.to_version)
    };
    let what = if payload.rules.is_empty() {
        payload.op.clone()
    } else {
        format!("{} {}", payload.op, payload.rules.join(", "))
    };
    // The renumbering writes the canon, which has no version of its own.
    let mut notice = if payload.standard == "canon" {
        format!("canon: {what}")
    } else {
        format!("{}: {what}, {version}", payload.standard)
    };
    for other in &payload.others {
        notice.push_str(&format!(
            "; {} v{} to v{}",
            other.standard, other.from_version, other.to_version
        ));
    }
    notice.push_str(&format!(
        "; {} file(s) written, nothing committed",
        payload.files.len()
    ));
    if let Some(id) = item {
        notice.push_str(&format!(
            "; from inbox item {id}: once it lands, canon inbox resolve {id} --applied {}@{}",
            payload.standard, payload.to_version
        ));
    }
    let warnings = payload
        .warnings
        .iter()
        .map(|warning| {
            format!(
                "{}: {} live rules, past its budget of {} ({})",
                payload.standard, warning.live, warning.line, warning.code
            )
        })
        .collect();
    let mut output = Output::new(Payload::Amend(payload));
    output.notice = Some(notice);
    output.warnings = warnings;
    output
}
