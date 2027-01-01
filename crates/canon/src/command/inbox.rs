//! The `inbox` command: list, show, import, draft and resolve inbox items. Each
//! handler maps its arguments to the `inbox` app's `Command`, calls
//! `app::inbox::exec`, and turns the `Outcome` into a payload (STD-02 R2).

use canon_core::app::inbox::{
    self, Filter, Imported, Listed, Outcome, Resolution, Scribe, Unnoted,
};
use canon_core::contract::{ItemId, Kind, StateName, WireItem};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::{Args, Subcommand, ValueEnum};
use cw_mcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

use super::change::{input, written};
use crate::error::usage_error;
use crate::output::{
    Failure, InboxBad, InboxDeferred, InboxImportPayload, InboxImported, InboxLinked,
    InboxListPayload, InboxSkipped, InboxStopped, Output, Payload,
};

pub(super) const INBOX_EXAMPLES: &str = "\
Examples:
  canon inbox list
  canon inbox show 1
  canon inbox import --from scribe
  canon inbox draft 1 --input change.json
  canon inbox resolve 1 --applied STD-01@2

An item is open, then drafted when a change is attached, then applied,
rejected or covered. canon amend --item writes a drafted change; resolve
records the outcome once it lands.";

pub(super) const LIST_EXAMPLES: &str = "\
Examples:
  canon inbox list
  canon inbox list --kind correction --all
  canon inbox list --canon house --json | jq '.items[].id'

Without --state it lists open and drafted items; --all adds the resolved.
Without --canon it lists the canon DIR names, or every canon when DIR names
none. Bad rows are listed whatever the filter.";

pub(super) const SHOW_EXAMPLES: &str = "\
Examples:
  canon inbox show 1
  canon inbox show 1 --json | jq .draft";

pub(super) const DRAFT_EXAMPLES: &str = "\
Examples:
  canon inbox draft 2 --input change.json
  cat change.json | canon inbox draft 2 --input -

The change is an amend input, checked as amend checks it before any canon
is read. A drafted item can be drafted again until it is resolved.";

pub(super) const RESOLVE_EXAMPLES: &str = "\
Examples:
  canon inbox resolve 2 --applied STD-01@2
  canon inbox resolve 3 --rejected 'the rule already allows it by design'
  canon inbox resolve 4 --covered 'STD-01 §R1'

Applied needs a drafted change; rejected and covered work from open or
drafted. A resolved item never changes again.";

pub(super) const IMPORT_EXAMPLES: &str = "\
Examples:
  canon inbox import --from scribe
  canon inbox import --from scribe --json | jq '.filed[].item.id'

Each active scribe standard entry no consumer has picked up is filed once,
as a correction for the canon DIR names, with the owner's words as its quote
and scribe:<entry id> as its source; its pickup is then noted under the
author canon. An entry already filed is noted, not filed again.

An entry that is refused is skipped with its reason. When the inbox fails to
file one any other way, the import stops there: it prints what it did and the
entry it stopped at, then exits non-zero with the failure's code.";

/// Arguments to `inbox`.
#[derive(Debug, Args)]
#[command(subcommand_required = true, arg_required_else_help = true)]
pub(crate) struct InboxArgs {
    /// What to do.
    #[command(subcommand)]
    pub(crate) command: InboxCommand,
}

/// The `inbox` verbs.
#[derive(Debug, Subcommand)]
pub(crate) enum InboxCommand {
    /// List inbox items, open and drafted by default
    #[command(after_help = LIST_EXAMPLES)]
    List(InboxListArgs),
    /// Show one inbox item
    #[command(after_help = SHOW_EXAMPLES)]
    Show(InboxShowArgs),
    /// File each new scribe standard entry once, as a correction
    #[command(after_help = IMPORT_EXAMPLES)]
    Import(InboxImportArgs),
    /// Attach an amend input to an open or drafted item
    #[command(after_help = DRAFT_EXAMPLES)]
    Draft(InboxDraftArgs),
    /// Record an item's outcome: applied, rejected or covered
    #[command(after_help = RESOLVE_EXAMPLES)]
    Resolve(InboxResolveArgs),
}

/// Arguments to `inbox list`, and the `inbox_list` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct InboxListArgs {
    /// Only this kind: gap, miss or correction [default: every kind]
    #[arg(long, value_name = "KIND")]
    #[serde(default)]
    pub(crate) kind: Option<String>,
    /// open, drafted, applied, rejected or covered [default: open and drafted]
    #[arg(long, value_name = "STATE")]
    #[serde(default)]
    pub(crate) state: Option<String>,
    /// Resolved items too [default: open and drafted only]
    #[arg(long)]
    #[serde(default)]
    pub(crate) all: bool,
    /// Only this canon's items [default: the one DIR names, else every canon]
    #[arg(long, value_name = "NAME")]
    #[serde(default)]
    pub(crate) canon: Option<String>,
    /// The directory whose canon.toml names the canon
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "super::here")]
    pub(crate) dir: PathBuf,
}

/// Arguments to `inbox show`, and the `inbox_show` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct InboxShowArgs {
    /// The item's id
    #[arg(value_name = "ID")]
    pub(crate) id: String,
}

/// Arguments to `inbox draft`, and the `inbox_draft` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct InboxDraftArgs {
    /// The item's id
    #[arg(value_name = "ID")]
    pub(crate) id: String,
    /// The change, as a JSON file, or - for standard input [default: none; required]
    #[arg(long, value_name = "FILE", required = true)]
    #[serde(skip)]
    pub(crate) input: Option<PathBuf>,
    /// The change: an amend input, a JSON object of op and the fields the op takes
    #[arg(skip)]
    #[serde(default)]
    pub(crate) change: Option<Value>,
}

/// Arguments to `inbox resolve`, and the `inbox_resolve` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
#[command(group(
    clap::ArgGroup::new("outcome")
        .required(true)
        .args(["applied", "rejected", "covered"])
))]
pub(crate) struct InboxResolveArgs {
    /// The item's id
    #[arg(value_name = "ID")]
    pub(crate) id: String,
    /// Applied as this STD-nn@version [default: none; one outcome required]
    #[arg(long, value_name = "STD-nn@v")]
    #[serde(default)]
    pub(crate) applied: Option<String>,
    /// Decided against, for this reason [default: none; one outcome required]
    #[arg(long, value_name = "REASON")]
    #[serde(default)]
    pub(crate) rejected: Option<String>,
    /// A rule already says it: STD-nn §Rn [default: none; one outcome
    /// required]
    #[arg(long, value_name = "RULE")]
    #[serde(default)]
    pub(crate) covered: Option<String>,
}

/// Where the CLI gets scribe entries.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum ScribeSource {
    Cli,
    Relay,
}

/// Arguments to `inbox import`, and the `inbox_import` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct InboxImportArgs {
    /// Where the entries come from: scribe [default: none; required]
    #[arg(
        long,
        value_name = "SOURCE",
        value_parser = ["scribe"],
        required = true,
        hide_possible_values = true
    )]
    pub(crate) from: String,
    /// File them for this canon [default: the one DIR names]
    #[arg(long, value_name = "NAME")]
    #[serde(default)]
    pub(crate) canon: Option<String>,
    /// How to read scribe [default: cli]
    #[arg(long, value_enum, value_name = "SOURCE")]
    #[serde(skip)]
    scribe_source: Option<ScribeSource>,
    /// For cli, the program to run [default: scribe]
    #[arg(
        long,
        value_name = "PROGRAM",
        default_value = "scribe",
        hide_default_value = true
    )]
    // Not a tool input: an MCP client never names a program canon runs.
    #[serde(skip, default = "scribe")]
    pub(crate) scribe_program: String,
    /// Spool or store [default: for cli, $SCRIBE_ROOT else ~/.scribe]
    #[arg(long, value_name = "DIR")]
    // Not a tool input: a client could point it at a store it wrote, and
    // its entries would be filed as the owner's words.
    #[serde(skip)]
    pub(crate) scribe_root: Option<PathBuf>,
    /// The directory whose canon.toml names the canon
    #[arg(value_name = "DIR", default_value = ".")]
    #[serde(default = "super::here")]
    pub(crate) dir: PathBuf,
}

/// The default scribe program.
fn scribe() -> String {
    String::from("scribe")
}

/// Run one `inbox` verb through the `inbox` app against `runtime` for
/// `origin`, pass the payload to `finish`, then settle the audit record.
pub(super) fn run<R>(
    args: InboxArgs,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    let command = match command(args.command) {
        Ok(command) => command,
        Err(err) => return (finish(Err(err)), None),
    };
    let (outcome, audit) = inbox::exec(runtime, origin, command).into_parts();
    let rendered = finish(outcome.map(output).or_else(stopped_output));
    (rendered, audit.settle())
}

/// An import that stopped part-way still prints what it did, and then fails
/// (STD-01 R30). Any other error is returned as it came.
fn stopped_output(err: Error) -> Result<Output, Error> {
    let Some(inbox::Error::ImportStopped(stopped)) = err.downcast_ref::<inbox::Error>() else {
        return Err(err);
    };
    let entry = InboxStopped {
        entry: stopped.entry.clone(),
        code: stopped.cause.code(),
        reason: stopped.cause.to_string(),
    };
    let mut output = import_output(stopped.imported.clone(), Some(entry));
    output.failure = Some(Failure::Import {
        kind: err.kind(),
        code: err.code(),
        message: err.to_string(),
    });
    Ok(output)
}

/// The app's command for one verb, or a usage error for an argument the
/// command line's parser would have refused.
fn command(verb: InboxCommand) -> Result<inbox::Command, Error> {
    Ok(match verb {
        InboxCommand::List(args) => inbox::Command::List(Filter {
            canon: args.canon,
            dir: args.dir,
            kind: args
                .kind
                .as_deref()
                .map(str::parse::<Kind>)
                .transpose()
                .map_err(usage)?,
            state: args
                .state
                .as_deref()
                .map(str::parse::<StateName>)
                .transpose()
                .map_err(usage)?,
            all: args.all,
        }),
        InboxCommand::Show(args) => inbox::Command::Show(id(&args.id)?),
        InboxCommand::Draft(args) => inbox::Command::Draft {
            id: id(&args.id)?,
            input: input(args.input, args.change)?,
        },
        InboxCommand::Import(args) => {
            if args.from != "scribe" {
                return Err(usage_error("--from takes scribe"));
            }
            let from = match args.scribe_source.unwrap_or(ScribeSource::Cli) {
                ScribeSource::Cli => Scribe::Cli {
                    program: args.scribe_program,
                    root: args.scribe_root,
                },
                ScribeSource::Relay => Scribe::Relay {
                    root: args.scribe_root.ok_or_else(|| {
                        usage_error("--scribe-source relay requires --scribe-root")
                    })?,
                },
            };
            inbox::Command::Import {
                from,
                canon: args.canon,
                dir: args.dir,
            }
        }
        InboxCommand::Resolve(args) => {
            let resolution = match (args.applied, args.rejected, args.covered) {
                (Some(pin), None, None) => Resolution::Applied(pin),
                (None, Some(reason), None) => Resolution::Rejected(reason),
                (None, None, Some(cite)) => Resolution::Covered(cite),
                _ => {
                    return Err(usage_error(
                        "pass exactly one of --applied, --rejected and --covered",
                    ));
                }
            };
            inbox::Command::Resolve {
                id: id(&args.id)?,
                resolution,
            }
        }
    })
}

/// An item id as typed.
fn id(text: &str) -> Result<ItemId, Error> {
    text.parse().map_err(usage)
}

/// A refused argument as a usage error.
fn usage(err: impl std::fmt::Display) -> Error {
    usage_error(&err.to_string())
}

/// The app's outcome as the payload every output mode renders, with a
/// notice for a write (STD-01 R30) or an empty listing (R16).
pub(super) fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Listed(Listed {
            items,
            bad,
            canon,
            path,
            shadowed,
        }) => {
            let payload = InboxListPayload {
                canon,
                items: items.iter().map(WireItem::from).collect(),
                bad: bad.iter().map(InboxBad::from).collect(),
            };
            let mut warnings: Vec<String> = payload.bad.iter().map(InboxBad::warning).collect();
            warnings.extend(shadowed_warning(shadowed));
            let notice = payload.items.is_empty().then(|| {
                let scope = payload.canon.as_ref().map_or_else(
                    || String::from("every canon"),
                    |canon| format!("canon {canon}"),
                );
                format!("no inbox item matches, for {scope}, in {}", path.display())
            });
            let mut output = Output::new(Payload::Inbox(payload));
            output.warnings = warnings;
            output.notice = notice;
            output
        }
        Outcome::Shown(item) => Output::new(Payload::Item(WireItem::from(&item))),
        Outcome::Changed { item, path } => {
            let payload = WireItem::from(&item);
            let done = match payload.state.as_str() {
                "open" => format!(
                    "filed {} {} for canon {}",
                    payload.kind, payload.id, payload.canon
                ),
                "drafted" => format!("drafted inbox item {}", payload.id),
                state => format!(
                    "inbox item {} is {state} ({})",
                    payload.id,
                    payload.outcome.clone().unwrap_or_default()
                ),
            };
            let mut output = Output::new(Payload::Item(payload));
            output.notice = Some(format!("{done}, in {}", path.display()));
            output
        }
        Outcome::Written { id, amended } => written(&amended, Some(id)),
        Outcome::Imported(imported) => import_output(imported, None),
    }
}

/// The warning for unresolved items a command backend shadows in the
/// built-in store, when there are any.
pub(super) fn shadowed_warning(shadowed: usize) -> Option<String> {
    (shadowed > 0).then(|| {
        format!(
            "the built-in store still holds {shadowed} unresolved item(s) the configured inbox backend does not see"
        )
    })
}

/// An import's payload, a warning per unconfirmed pickup, and a notice of
/// what it did. `stopped` is the entry it stopped at, when it did.
fn import_output(imported: Imported, stopped: Option<InboxStopped>) -> Output {
    let Imported {
        canon,
        filed,
        already,
        skipped,
        deferred,
        bad,
        path,
    } = imported;
    let payload = InboxImportPayload {
        canon,
        filed: filed
            .into_iter()
            .map(|filed| InboxImported {
                entry: filed.entry,
                item: WireItem::from(&filed.item),
                unnoted: filed.unnoted,
            })
            .collect(),
        already: already
            .into_iter()
            .map(|linked| InboxLinked {
                entry: linked.entry,
                id: linked.id.to_string(),
                unnoted: linked.unnoted,
            })
            .collect(),
        skipped: skipped
            .into_iter()
            .map(|skipped| InboxSkipped {
                entry: skipped.entry,
                reason: skipped.reason,
            })
            .collect(),
        deferred: deferred
            .into_iter()
            .map(|deferred| InboxDeferred {
                entry: deferred.entry,
                until: deferred.until,
            })
            .collect(),
        bad: bad.iter().map(InboxBad::from).collect(),
        stopped,
    };
    let unnoted = payload
        .filed
        .iter()
        .map(|filed| (&filed.entry, &filed.unnoted))
        .chain(
            payload
                .already
                .iter()
                .map(|linked| (&linked.entry, &linked.unnoted)),
        );
    let mut warnings: Vec<String> = unnoted
        .filter_map(|(entry, issue)| match issue {
            None => None,
            Some(Unnoted::NotNoted(why)) => Some(format!(
                "scribe entry {entry}: pickup not noted or queued, a later import retries it while the entry is active and not yet picked up: {why}"
            )),
            Some(Unnoted::OutcomeUnknown(why)) => Some(format!("scribe entry {entry}: {why}")),
        })
        .collect();
    warnings.extend(payload.bad.iter().map(InboxBad::warning));
    let stop = payload
        .stopped
        .as_ref()
        .map_or_else(String::new, |stopped| {
            format!(", stopped at {}", stopped.entry)
        });
    let notice = format!(
        "imported {} scribe entries for canon {} ({} filed before, {} skipped, {} deferred{stop}), in {}",
        payload.filed.len(),
        payload.canon,
        payload.already.len(),
        payload.skipped.len(),
        payload.deferred.len(),
        path.display()
    );
    let mut output = Output::new(Payload::Import(payload));
    output.warnings = warnings;
    output.notice = Some(notice);
    output
}
