//! The `adopt` command: add standards to, or remove them from, an
//! adopter's declared set, or list the ones its canon offers. The handler
//! maps the arguments to the `adopt` app's `Command`, calls
//! `app::adopt::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use canon_core::app::adopt::{self, Change, Checked, Detected, Outcome};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::Args;
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

use crate::error::usage_error;
use crate::output::{AdoptListPayload, AdoptPayload, OfferedPayload, Output, Payload};

pub(super) const ADOPT_EXAMPLES: &str = "\
Examples:
  canon fetch --canon-url https://example.invalid/canon
  canon adopt --list --canon-url https://example.invalid/canon
  canon adopt STD-01 --canon-url https://example.invalid/canon
  canon adopt STD-05
  canon adopt --remove STD-05 --json

It edits [adopt] standards in canon.toml and nothing else: comments and
order are kept, and nothing is vendored. Run 'canon sync' next.

Adding ids and --list read the canon's mirror in the data directory. With no
mirror yet, adding ids fetches the canon there, with your git credentials,
and says so; --list only reads, so run 'canon fetch' first, with --canon-url
when there is no [adopt] table. 'canon fetch' also brings a mirror up to
date. An id the canon lacks or retired is refused. A canon at a local path
or a file:// URL has no mirror: ids are added unchecked, with a warning, and
--list is refused. --remove reads no canon.

Format 1 and 2 [adopt] tables are edited alike. A change that would give the
table a 'canon lint' error, such as adding a declined standard, is refused
and writes nothing; a new lint warning is printed. A new table takes the
canon's format, or format 1 when the canon has no mirror. A new format 2
table has no profile, so every part applies; a notice names the profile keys
whose detect globs match the repository, or why they could not be
determined.";

/// Arguments to `adopt`, and the `adopt` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(
    crate = "cw_mcp::schemars",
    extend("not" = {
        "anyOf": [
            {
                "required": ["remove", "canon_url"],
                "properties": {
                    "remove": {"const": true},
                    "canon_url": {"type": "string"}
                }
            },
            {
                "required": ["list", "remove"],
                "properties": {
                    "list": {"const": true},
                    "remove": {"const": true}
                }
            },
            {
                "required": ["list", "ids"],
                "properties": {
                    "list": {"const": true},
                    "ids": {"minItems": 1}
                }
            },
            {
                "properties": {
                    "list": {"const": false},
                    "ids": {"maxItems": 0}
                }
            }
        ]
    })
)]
pub(crate) struct AdoptArgs {
    /// The standard ids to add, or with --remove to drop, as STD-nn;
    /// required without --list
    #[arg(value_name = "STD-nn", required_unless_present = "list")]
    #[serde(default)]
    pub(crate) ids: Vec<String>,
    /// List the standards the canon offers instead [default: false]
    #[arg(long, conflicts_with_all = ["ids", "remove"])]
    #[serde(default)]
    pub(crate) list: bool,
    /// Drop the ids from the declared set instead of adding them [default:
    /// add]
    #[arg(long)]
    #[serde(default)]
    pub(crate) remove: bool,
    /// Canon repository URL, needed without an [adopt] table
    /// [default: none]
    #[arg(long, value_name = "URL", conflicts_with = "remove")]
    #[serde(default)]
    pub(crate) canon_url: Option<String>,
    /// The repository's root, where canon.toml is [default: .]
    #[arg(
        long,
        value_name = "DIR",
        default_value = ".",
        hide_default_value = true
    )]
    #[serde(default = "super::here")]
    pub(crate) dir: PathBuf,
}

/// Run `adopt` through the `adopt` app against `runtime` for `origin`, pass
/// the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: AdoptArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = match command(args) {
        Ok(command) => command,
        Err(err) => return (finish(Err(err)), None),
    };
    let (outcome, audit) = adopt::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output));
    (rendered, audit.settle())
}

/// The app's command, or a usage error for a combination the command line's
/// parser refuses and an MCP client can still send.
fn command(args: AdoptArgs) -> Result<adopt::Command, Error> {
    if args.list {
        if args.remove || !args.ids.is_empty() {
            return Err(usage_error("--list takes no ids and no --remove"));
        }
        return Ok(adopt::Command::List {
            root: args.dir,
            canon: args.canon_url,
        });
    }
    let change = if args.remove {
        Change::Remove
    } else {
        Change::Add
    };
    Ok(adopt::Command::Declare {
        root: args.dir,
        change,
        ids: args.ids,
        canon: args.canon_url,
    })
}

/// The app's outcome as the payload every output mode renders, with a
/// notice naming what was changed (STD-01 R30).
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Declared {
            root,
            change,
            ids,
            standards,
            created,
            checked,
            warnings,
            detected,
        } => {
            let root = root.display().to_string();
            let (verb, change) = match change {
                Change::Add => ("added", "add"),
                Change::Remove => ("removed", "remove"),
            };
            let file = if created {
                "created canon.toml"
            } else {
                "canon.toml"
            };
            let (checked, fetched_from, warning) = match checked {
                Checked::NotNeeded => (false, None, None),
                Checked::NoMirror => (false, None, Some(unchecked(&ids))),
                Checked::Offered { fetched } => (true, fetched, None),
            };
            let mut notice = format!(
                "{root}: {verb} {} in {file}; {} standard(s) declared, nothing vendored",
                ids.join(", "),
                standards.len()
            );
            if let Some(url) = &fetched_from {
                notice.push_str(&format!("; {}", fetched(url)));
            }
            if let Some(detected) = &detected {
                notice.push_str(&format!("; {}", unprofiled(detected)));
            }
            let mut output = Output::new(Payload::Adopt(AdoptPayload {
                root,
                change: change.to_owned(),
                ids,
                standards,
                checked,
                fetched_from,
            }));
            output.notice = Some(notice);
            output.warnings.extend(warning);
            output.warnings.extend(
                warnings
                    .into_iter()
                    .map(|finding| format!("{}: {}", finding.code, finding.message)),
            );
            output
        }
        Outcome::Listed {
            root,
            url,
            name,
            commit,
            standards,
        } => {
            // A list that matched nothing says what it searched (STD-01
            // R16).
            let notice = standards
                .is_empty()
                .then(|| format!("the canon {url} has no standards at {commit}"));
            let mut output = Output::new(Payload::AdoptList(AdoptListPayload {
                root: root.display().to_string(),
                url,
                name,
                commit,
                standards: standards
                    .into_iter()
                    .map(|standard| OfferedPayload {
                        id: standard.id,
                        version: standard.version,
                        title: standard.title,
                        status: standard.status,
                        declared: standard.declared,
                    })
                    .collect(),
            }));
            output.notice = notice;
            output
        }
    }
}

/// What a run that filled the canon's first mirror says.
fn fetched(url: &str) -> String {
    format!("fetched the canon {url} into the data directory")
}

/// What a run that started a format 2 table says of its profile, given what
/// profile detection found in the repository.
fn unprofiled(detected: &Detected) -> String {
    let matched = match detected {
        Detected::Matched(keys) if keys.is_empty() => {
            "no profile key's detect globs match this repository".to_owned()
        }
        Detected::Matched(keys) => format!(
            "detect globs match this repository for the profile key(s) {}",
            keys.join(", ")
        ),
        Detected::Unread { reason } => {
            format!("matching profile keys could not be determined ({reason})")
        }
    };
    format!(
        "the new format 2 [adopt] table has no profile, so every part applies; {matched}; \
         [adopt] profile narrows what applies"
    )
}

/// The warning for ids written without reading their canon. The URL is left
/// out: one no mirror takes may hold a credential.
fn unchecked(ids: &[String]) -> String {
    format!(
        "{} not checked against the canon: [adopt] canon is not an https, ssh or git URL, so it \
         has no mirror; 'canon sync --canon <dir>' refuses an id the canon lacks",
        ids.join(", ")
    )
}
