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

mod audit;

mod baseline;

mod certify;

mod check;

mod common;

mod due;

mod fetch;

mod foresight;

mod health;

mod inbox;

mod init;

mod lint;

mod migrate;

mod reindex;

mod resolve;

mod setup;

mod status;

mod upkeep;

mod sync;

pub(crate) use adopt::AdoptPayload;
pub(crate) use amend::AmendPayload;
pub(crate) use audit::{AuditFinding, AuditPayload, AuditRule};
pub(crate) use baseline::{BaselineEntry, BaselinePayload, BaselineRemoved};
pub(crate) use certify::{CertifyPayload, CertifyRow};
pub(crate) use check::{CheckBase, CheckCanon, CheckPayload, CheckRaised, CheckStandard};
pub(crate) use common::error::{fail, finish_parse_error};
pub(crate) use common::payload::{Failure, Output, Payload};
pub(crate) use common::render::{audit_warning, finish};
pub(crate) use common::terminal::{decide, sink};
pub(crate) use due::{DueFile, DueOwed, DuePayload, DueRule, DueStandard};
pub(crate) use fetch::FetchPayload;
pub(crate) use foresight::ForesightPayload;
pub(crate) use health::{
    HealthAdopter, HealthAdopters, HealthAnswered, HealthChecks, HealthCount, HealthFiled,
    HealthMonth, HealthOrigin, HealthPart, HealthPass, HealthPayload, HealthReading, HealthRepo,
    HealthValue,
};
pub(crate) use inbox::{
    InboxBad, InboxDeferred, InboxImportPayload, InboxImported, InboxItem, InboxLinked,
    InboxListPayload, InboxSkipped, InboxUnnoted,
};
pub(crate) use init::InitPayload;
pub(crate) use lint::LintPayload;
pub(crate) use migrate::MigratePayload;
pub(crate) use reindex::ReindexPayload;
pub(crate) use resolve::{
    ResolveBound, ResolveCitation, ResolveCluster, ResolveError, ResolveHeading, ResolveIndex,
    ResolvePayload, ResolveReason, ResolveRule, ResolveStandard,
};
pub(crate) use setup::{SetupFile, SetupPayload, SetupProvider};
pub(crate) use status::{
    PATHS_SHOWN, StatusAdopter, StatusBaseline, StatusInbox, StatusIntegrity, StatusLint,
    StatusOldest, StatusPayload, StatusPin, StatusScript, StatusStandard, StatusUpkeep,
};
pub(crate) use sync::{SyncChangelog, SyncDeviation, SyncPayload, SyncScript, SyncStandard};
pub(crate) use upkeep::{
    UpkeepCandidate, UpkeepClosedPayload, UpkeepKeptPayload, UpkeepKind, UpkeepPayload, UpkeepRule,
    UpkeepUnread,
};
