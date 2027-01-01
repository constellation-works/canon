//! Renders payloads and command views through the kit; imports error.
//!
//! The output layer: what this program shows, written through the kit.
//!
//! The mechanism is cw-cli's: one terminal decision ([`Terminal`]), the sink
//! that is the only path to stdout and stderr ([`Sink`]), error rendering
//! with the exit code from the error's kind ([`Sink::report`]), and the
//! table layout. stdout carries the payload and nothing else; notices,
//! warnings and errors go to stderr in every mode (STD-01 R12), and a closed
//! reader ends the writes, not the command (STD-01 R13). What stays here is
//! the program's own: its payloads, each command's human view (a table, or
//! the detail text of one record), and the colour role of each value.

mod adopt;
mod amend;
mod baseline;
mod check;
mod common;
mod completion;
mod fetch;
mod inbox;
mod init;
mod lint;
mod resolve;
mod setup;
mod status;
mod sync;

pub(crate) use adopt::{AdoptListPayload, AdoptPayload, OfferedPayload};
pub(crate) use amend::AmendPayload;
pub(crate) use baseline::{BaselineEntry, BaselinePayload, BaselineRemoved};
pub(crate) use check::{
    CheckBase, CheckByRulePayload, CheckCanon, CheckDeclaration, CheckFinding, CheckPayload,
    CheckRaised, CheckRule, CheckStandard,
};
pub(crate) use common::error::{fail, finish_parse_error};
pub(crate) use common::payload::{Failure, Output, Payload};
pub(crate) use common::render::{audit_warning, finish};
pub(crate) use common::terminal::{decide, sink};
pub(crate) use completion::completions;
pub(crate) use fetch::FetchPayload;
pub(crate) use inbox::{
    InboxBad, InboxDeferred, InboxImportPayload, InboxImported, InboxLinked, InboxListPayload,
    InboxSkipped, InboxStopped,
};
pub(crate) use init::InitPayload;
pub(crate) use lint::{LintPayload, severity_label};
pub(crate) use resolve::{
    ResolveBound, ResolveCitation, ResolveCluster, ResolveError, ResolveHeading, ResolveIndex,
    ResolvePayload, ResolveReason, ResolveRule, ResolveStandard,
};
pub(crate) use setup::{SetupFile, SetupPayload, SetupProvider};
pub(crate) use status::{
    PATHS_SHOWN, StatusAdopter, StatusBaseline, StatusInbox, StatusIntegrity, StatusLint,
    StatusOldest, StatusPayload, StatusPin, StatusScript, StatusStandard,
};
pub(crate) use sync::{
    SyncChangelog, SyncDeviation, SyncPayload, SyncRetired, SyncRule, SyncScript, SyncStandard,
};
