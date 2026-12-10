//! The machine-output contract (STD-01 R6, R10, R11).
//!
//! Every rendering — table, tab-separated, JSON — is derived from these
//! structs, so the human and machine views cannot disagree about what exists.
//! The JSON field names and types are a public contract: renaming, removing
//! or retyping one is a breaking change, pinned by the output goldens. This
//! shape is deliberately separate from the store's persisted document.

use crate::output::adopt::AdoptPayload;
use crate::output::amend::AmendPayload;
use crate::output::audit::AuditPayload;
use crate::output::baseline::BaselinePayload;
use crate::output::certify::CertifyPayload;
use crate::output::check::CheckPayload;
use crate::output::due::DuePayload;
use crate::output::fetch::FetchPayload;
use crate::output::foresight::ForesightPayload;
use crate::output::health::HealthPayload;
use crate::output::inbox::{InboxImportPayload, InboxItem, InboxListPayload};
use crate::output::init::InitPayload;
use crate::output::lint::LintPayload;
use crate::output::migrate::MigratePayload;
use crate::output::reindex::ReindexPayload;
use crate::output::resolve::ResolvePayload;
use crate::output::setup::SetupPayload;
use crate::output::status::StatusPayload;
use crate::output::sync::SyncPayload;
use crate::output::upkeep::{UpkeepClosedPayload, UpkeepKeptPayload, UpkeepPayload};
use serde::Serialize;

/// What a command produced, before rendering: the payload for stdout and
/// the lines for stderr.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Output {
    /// What goes to stdout.
    pub(crate) payload: Payload,
    /// One stderr line, printed in every mode when present (STD-01 R12):
    /// for a write, the record and the file it went to (R30); for a list,
    /// what was searched when nothing matched (R16) or that it was cut
    /// (R34).
    pub(crate) notice: Option<String>,
    /// One stderr warning per problem the command met but did not fail on.
    pub(crate) warnings: Vec<String>,
    /// Why the command line exits 1 after printing the payload: a report
    /// that found errors (STD-01 R20). An MCP tool returns the payload alone.
    pub(crate) failure: Option<Failure>,
}

impl Output {
    /// `payload` with no notice and no warning.
    pub(crate) fn new(payload: Payload) -> Self {
        Self {
            payload,
            notice: None,
            warnings: Vec::new(),
            failure: None,
        }
    }
}

/// A failure the payload itself reports, raised after it is printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// A lint of the canon in `dir` found `errors` errors.
    Lint {
        /// The directory the canon was read from.
        dir: String,
        /// How many errors the lint found.
        errors: usize,
    },
    /// The canon in `dir`, migrated, would have `errors` lint errors, so
    /// nothing was written.
    Migrate {
        /// The root the canon was read from.
        dir: String,
        /// How many errors the lint of the migrated canon found.
        errors: usize,
    },
    /// The adopter's `check.sh` under `path` found something: it exited 1.
    Check {
        /// The vendored directory.
        path: String,
        /// The first failure it printed.
        finding: Option<String>,
    },
    /// The adopter's `check.sh` under `path` could not run: any exit but
    /// 0 and 1, a signal, or its deadline.
    CheckCannotRun {
        /// The vendored directory.
        path: String,
        /// How it ended.
        why: String,
    },
}

/// The payload a command produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Payload {
    /// A lint of a canon.
    Lint(LintPayload),
    /// A started canon.
    Init(InitPayload),
    /// The files a migration wrote.
    Migrate(MigratePayload),
    /// A changed adopter declaration.
    Adopt(AdoptPayload),
    /// A change written to a standard.
    Amend(AmendPayload),
    /// The indexes a reindex wrote.
    Reindex(ReindexPayload),
    /// A fetched canon mirror.
    Fetch(FetchPayload),
    /// A sync of the vendored standards.
    Sync(SyncPayload),
    /// The foresight questions and the canon's answers.
    Foresight(ForesightPayload),
    /// An adopter's check.
    Check(CheckPayload),
    /// The standards binding a change.
    Resolve(ResolvePayload),
    /// The ledger rows a certification wrote.
    Certify(CertifyPayload),
    /// The findings of a repository, counted per rule.
    Audit(AuditPayload),
    /// A rewritten baseline.
    Baseline(BaselinePayload),
    /// The ledgers' totals and a batch of due files.
    Due(DuePayload),
    /// A reading of a canon and its adopters.
    Status(StatusPayload),
    /// One inbox item: filed, drafted, resolved or shown.
    Item(InboxItem),
    /// A listing of the inbox.
    Inbox(InboxListPayload),
    /// An upkeep pass's candidates.
    Upkeep(UpkeepPayload),
    /// A kept rule.
    UpkeepKept(UpkeepKeptPayload),
    /// A closed upkeep pass.
    UpkeepClosed(UpkeepClosedPayload),
    /// What an import filed, found filed and skipped.
    Import(InboxImportPayload),
    /// The health readings of a canon.
    Health(HealthPayload),
    /// What setup installed, removed or left.
    Setup(SetupPayload),
}

impl Payload {
    /// What `--json` prints for this payload, and what an MCP tool returns:
    /// one value, so the two surfaces cannot disagree (STD-01 R6, R10).
    pub(crate) fn json(&self) -> Json<'_> {
        match self {
            Self::Lint(lint) => Json::Lint(lint),
            Self::Init(init) => Json::Init(init),
            Self::Migrate(migrate) => Json::Migrate(migrate),
            Self::Adopt(adopt) => Json::Adopt(adopt),
            Self::Amend(amend) => Json::Amend(amend),
            Self::Reindex(reindex) => Json::Reindex(reindex),
            Self::Fetch(fetch) => Json::Fetch(fetch),
            Self::Sync(sync) => Json::Sync(sync),
            Self::Foresight(foresight) => Json::Foresight(foresight),
            Self::Check(check) => Json::Check(check),
            Self::Resolve(resolve) => Json::Resolve(resolve),
            Self::Certify(certify) => Json::Certify(certify),
            Self::Audit(audit) => Json::Audit(audit),
            Self::Baseline(baseline) => Json::Baseline(baseline),
            Self::Due(due) => Json::Due(due),
            Self::Status(status) => Json::Status(status),
            Self::Item(item) => Json::Item(item),
            Self::Inbox(list) => Json::Inbox(list),
            Self::Upkeep(upkeep) => Json::Upkeep(upkeep),
            Self::UpkeepKept(kept) => Json::UpkeepKept(kept),
            Self::UpkeepClosed(closed) => Json::UpkeepClosed(closed),
            Self::Import(imported) => Json::Import(imported),
            Self::Health(health) => Json::Health(health),
            Self::Setup(setup) => Json::Setup(setup),
        }
    }
}

/// A payload's machine form: each variant serializes as its own shape.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum Json<'a> {
    /// A lint's report.
    Lint(&'a LintPayload),
    /// The files a started canon wrote.
    Init(&'a InitPayload),
    /// The standards a migration wrote an index for.
    Migrate(&'a MigratePayload),
    /// The standards an adopter declares after the change.
    Adopt(&'a AdoptPayload),
    /// The files a change wrote.
    Amend(&'a AmendPayload),
    /// The standards a reindex looked at and the files it wrote.
    Reindex(&'a ReindexPayload),
    /// The mirror a fetch cloned or updated.
    Fetch(&'a FetchPayload),
    /// What a sync vendored and changed.
    Sync(&'a SyncPayload),
    /// The questions and their answers.
    Foresight(&'a ForesightPayload),
    /// What a check printed and each pin's distance.
    Check(&'a CheckPayload),
    /// The standards binding a change, and why.
    Resolve(&'a ResolvePayload),
    /// The ledger rows written and dropped.
    Certify(&'a CertifyPayload),
    /// The counts per rule and the bounded findings.
    Audit(&'a AuditPayload),
    /// The entries a baseline holds and those removed.
    Baseline(&'a BaselinePayload),
    /// Each standard's totals and the batch.
    Due(&'a DuePayload),
    /// A canon and its adopters, read.
    Status(&'a StatusPayload),
    /// One inbox item.
    Item(&'a InboxItem),
    /// The items a listing selected, and the bad rows.
    Inbox(&'a InboxListPayload),
    /// The candidates of each kind.
    Upkeep(&'a UpkeepPayload),
    /// The rule kept and why.
    UpkeepKept(&'a UpkeepKeptPayload),
    /// The line that closed a pass.
    UpkeepClosed(&'a UpkeepClosedPayload),
    /// The entries an import filed, found filed and skipped.
    Import(&'a InboxImportPayload),
    /// Each reading, available or with its reason.
    Health(&'a HealthPayload),
    /// What setup did for each provider, and what is left.
    Setup(&'a SetupPayload),
}
