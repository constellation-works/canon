//! The `note` noun: its subcommands, their flags and help, and their
//! handlers. A handler maps the parsed arguments to the `note` app's
//! `Command`, calls `app::note::exec`, and turns the `Outcome` into a payload
//! (STD-02 R2); rendering happens later, in `output`, from the payload alone.
//!
//! A noun this small is one file. When a noun grows (more verbs, or verbs with
//! helpers of their own), it becomes a directory split along the verbs:
//! `note/mod.rs` for `NoteCommand` and dispatch, `note/add.rs`,
//! `note/list.rs`, `note/show.rs` each holding a verb's `Args` and handler,
//! `note/support.rs` for what they share, and `note/tests/` beside them.
//! STD-02 R18: split along responsibilities, not by length alone.

use crate::command::common::input;
use crate::error;
use crate::output::{
    ListedNotePayload, NotePayload, NoteSummaryPayload, Output, Payload, SkippedRecord,
};
use canon_core::app::note::{self, Limit, ListFilter, NewNote, NoteList, Outcome};
use canon_core::contract::{Body, NoteId, Priority, Tag, Title};
use canon_core::{AuditWarning, Error, Origin, Runtime};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{ArgAction, Args, Subcommand};
use cw_mcp::schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;
use std::borrow::Cow;
use std::num::NonZeroUsize;

pub(super) const NOTE_EXAMPLES: &str = "\
Examples:
  canon note add \"Renew passport\" --tag admin
  canon note list --priority high
  canon note show <id>";

const ADD_EXAMPLES: &str = "\
Examples:
  canon note add \"Buy milk\"
  canon note add \"Draft the report\" --tag work --tag writing --priority high
  canon note add \"Ideas\" --body \"longer text, shown by note show\" --json";

const LIST_EXAMPLES: &str = "\
Examples:
  canon note list
  canon note list --tag work --limit 10
  canon note list --all
  canon note list --include-body --json
  canon note list --json | jq '.notes[].title'
  canon note list --all | wc -l";

const SHOW_EXAMPLES: &str = "\
Examples:
  canon note show <id>
  canon note show <id> --json";

/// Verbs on the `note` noun.
#[derive(Debug, Subcommand)]
pub(crate) enum NoteCommand {
    /// Add a note and print it
    #[command(after_help = ADD_EXAMPLES)]
    Add(AddArgs),
    /// List notes, oldest first
    #[command(after_help = LIST_EXAMPLES)]
    List(ListArgs),
    /// Show one note in full, including its body
    #[command(after_help = SHOW_EXAMPLES)]
    Show(ShowArgs),
}

/// Arguments to `note add`, and the `note_add` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct AddArgs {
    /// The note's title: one line, at most 200 characters
    #[arg(value_name = "TITLE")]
    #[serde(deserialize_with = "input::parsed")]
    #[schemars(with = "String")]
    pub(crate) title: Title,

    /// Longer text, shown by `note show` and in --json output; not blank [default: none]
    #[arg(long, value_name = "TEXT")]
    #[serde(default, deserialize_with = "input::parsed_option")]
    #[schemars(with = "Option<String>")]
    pub(crate) body: Option<Body>,

    /// Label the note; repeat for several (lowercase letters, digits, '-') [default: none]
    #[arg(long = "tag", value_name = "TAG", action = ArgAction::Append)]
    #[serde(default, deserialize_with = "input::parsed_list")]
    #[schemars(with = "Vec<String>")]
    pub(crate) tags: Vec<Tag>,

    /// How much it matters [default: normal]
    #[arg(long, value_name = "PRIORITY", value_parser = priority_parser())]
    #[serde(default)]
    #[schemars(with = "Option<PriorityName>")]
    pub(crate) priority: Option<Priority>,
}

/// Arguments to `note list`, and the `note_list` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct ListArgs {
    /// Only notes with this tag [default: any]
    #[arg(long, value_name = "TAG")]
    #[serde(default, deserialize_with = "input::parsed_option")]
    #[schemars(with = "Option<String>")]
    pub(crate) tag: Option<Tag>,

    /// Only notes at this priority [default: any]
    #[arg(long, value_name = "PRIORITY", value_parser = priority_parser())]
    #[serde(default)]
    #[schemars(with = "Option<PriorityName>")]
    pub(crate) priority: Option<Priority>,

    /// Show at most this many of the matching notes, 1 or more; --json reports the
    /// total and whether the list was cut [default: 20]
    #[arg(long, value_name = "N", conflicts_with = "all")]
    #[serde(default)]
    pub(crate) limit: Option<NonZeroUsize>,

    /// Show every matching note instead of the default limit [default: false]
    #[arg(long, conflicts_with = "limit")]
    #[serde(default)]
    pub(crate) all: bool,

    /// Include each note's body in the result [default: false]
    #[arg(long)]
    #[serde(default)]
    pub(crate) include_body: bool,
}

impl ListArgs {
    /// Checks clap enforces on the CLI that an MCP caller can still violate
    /// in JSON.
    fn check(&self) -> Result<(), Error> {
        if self.all && self.limit.is_some() {
            return Err(error::usage_error("--limit cannot be used with --all"));
        }
        Ok(())
    }
}

/// Arguments to `note show`, and the `note_show` tool's input.
#[derive(Debug, Args, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "cw_mcp::schemars")]
pub(crate) struct ShowArgs {
    /// The note's id, as printed by `note list`
    #[arg(value_name = "ID")]
    #[schemars(with = "NoteIdSchema")]
    pub(crate) id: NoteId,
}

/// A priority's schema for a tool's input: a string, one of the same names
/// the parser accepts (STD-01 R25). `Priority` deserializes itself from
/// those names.
pub(crate) struct PriorityName;

impl JsonSchema for PriorityName {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Priority")
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "enum": Priority::NAMES })
    }
}

/// A note id's schema for a tool's input: an integer in
/// [`NoteId::FIRST`]..=[`NoteId::MAX`] (1 to `i64::MAX`), derived from the
/// domain type so the advertised range matches what [`NoteId`] accepts
/// (STD-01 R25, R36).
pub(crate) struct NoteIdSchema;

impl JsonSchema for NoteIdSchema {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("NoteId")
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "integer",
            "minimum": NoteId::FIRST.get(),
            "maximum": NoteId::MAX.get(),
        })
    }
}

/// Run one `note` verb through the `note` app, pass the payload to
/// `finish`, then settle the audit record.
pub(super) fn run<R>(
    command: NoteCommand,
    runtime: &Runtime,
    origin: &Origin,
    finish: impl FnOnce(Result<Output, Error>) -> R,
) -> (R, Option<AuditWarning>) {
    if let NoteCommand::List(args) = &command
        && let Err(err) = args.check()
    {
        return (finish(Err(err)), None);
    }
    let include_body = matches!(
        &command,
        NoteCommand::List(args) if args.include_body
    );
    let (outcome, audit) = note::exec(runtime, origin, app_command(command)).into_parts();
    let rendered = finish(outcome.map(|outcome| output(outcome, include_body)));
    (rendered, audit.settle())
}

/// Allowed priorities come from the domain type, so help and parsing cannot
/// drift from it (STD-01 R25).
fn priority_parser() -> impl TypedValueParser<Value = Priority> {
    PossibleValuesParser::new(Priority::NAMES).try_map(|value| value.parse::<Priority>())
}

/// The parsed arguments as the app's command.
fn app_command(command: NoteCommand) -> note::Command {
    match command {
        NoteCommand::Add(args) => note::Command::Add(NewNote {
            title: args.title,
            body: args.body,
            tags: args.tags,
            priority: args.priority.unwrap_or_default(),
        }),
        NoteCommand::List(args) => note::Command::List(ListFilter {
            tag: args.tag,
            priority: args.priority,
            limit: if args.all {
                Limit::All
            } else {
                args.limit.map_or(Limit::Default, Limit::Count)
            },
        }),
        NoteCommand::Show(args) => note::Command::Show(args.id),
    }
}

/// The app's outcome as the payload every output mode renders.
fn output(outcome: Outcome, include_body: bool) -> Output {
    match outcome {
        Outcome::Added { note, path } => {
            // Name what was written and where (STD-01 R30); `id` is in the payload.
            let notice = format!("added note {} to {}", note.id, path.display());
            Output {
                notice: Some(notice),
                ..Output::new(Payload::Note(NotePayload::from(&note)))
            }
        }
        Outcome::Listed {
            list,
            filter,
            bad_records,
        } => {
            let notes = list
                .notes
                .iter()
                .map(|note| {
                    if include_body {
                        ListedNotePayload::Full(NotePayload::from(note))
                    } else {
                        ListedNotePayload::Summary(NoteSummaryPayload::from(note))
                    }
                })
                .collect();
            Output {
                payload: Payload::Notes {
                    notes,
                    total: list.total,
                    include_body,
                    skipped: bad_records
                        .iter()
                        .map(|bad| SkippedRecord {
                            record: bad.locator.to_string(),
                            reason: bad.reason.to_string(),
                        })
                        .collect(),
                },
                notice: list_notice(&filter, &list),
                warnings: bad_records.iter().map(ToString::to_string).collect(),
                skipped: Vec::new(),
                failure: None,
            }
        }
        Outcome::Shown { note, bad_records } => Output {
            warnings: bad_records.iter().map(ToString::to_string).collect(),
            skipped: bad_records
                .iter()
                .map(|bad| SkippedRecord {
                    record: bad.locator.to_string(),
                    reason: bad.reason.to_string(),
                })
                .collect(),
            ..Output::new(Payload::Note(NotePayload::from(&note)))
        },
    }
}

/// The stderr line for a list, if it needs one: nothing matched (STD-01
/// R16), or the limit cut the list (R34). A full, non-empty list has none.
fn list_notice(filter: &ListFilter, listed: &NoteList) -> Option<String> {
    if listed.total == 0 {
        Some(empty_notice(filter))
    } else if listed.truncated() {
        Some(format!(
            "showing {} of {} matching notes; pass --limit <N> or --all to see more",
            listed.notes.len(),
            listed.total
        ))
    } else {
        None
    }
}

/// The line for an empty result, naming what was searched (STD-01 R16).
fn empty_notice(filter: &ListFilter) -> String {
    let mut criteria = Vec::new();
    if let Some(tag) = &filter.tag {
        criteria.push(format!("--tag {}", tag.as_str()));
    }
    if let Some(priority) = filter.priority {
        criteria.push(format!("--priority {priority}"));
    }
    if criteria.is_empty() {
        String::from("no notes yet; add one with: canon note add <title>")
    } else {
        format!("no notes match {}", criteria.join(" "))
    }
}
