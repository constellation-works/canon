//! Install and remove under setup.lock, recovering before reading receipts.

use super::file::guarded;
use super::provider;
use super::recovery::{self, Decision};
use super::{Action, Error, FileReport, Outcome, Provider, ProviderReport, ProviderState};
use crate::composition::Ctx;
use crate::contract::Installed;
use crate::worktree::Worktree;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// The lock two setups of one data directory take in turn.
const LOCK: &str = "setup";

/// What the providers of one run came to: each one's report, the steps
/// the successful ones leave, the first error and whether any succeeded.
#[derive(Default)]
struct Tally {
    reports: Vec<ProviderReport>,
    next: Vec<String>,
    first_failure: Option<Error>,
    succeeded: bool,
}

impl Tally {
    /// Count one provider whose files and receipt are handled. On success
    /// it is reported in `done` with its `steps`; on failure it is reported
    /// skipped with the error and the files handled so far.
    fn record(
        &mut self,
        provider: Provider,
        root: PathBuf,
        result: Result<(), Error>,
        files: Vec<FileReport>,
        (done, steps): (ProviderState, fn(Provider) -> Vec<String>),
    ) {
        match result {
            Ok(()) => {
                self.succeeded = true;
                for step in steps(provider) {
                    if !self.next.contains(&step) {
                        self.next.push(step);
                    }
                }
                if let Some(report) = self.reports.iter_mut().find(|report| {
                    report.provider == provider && report.root == root && report.state == done
                }) {
                    for file in files {
                        if let Some(previous) =
                            report.files.iter_mut().find(|old| old.path == file.path)
                        {
                            *previous = file;
                        } else {
                            report.files.push(file);
                        }
                    }
                    return;
                }
                self.reports.push(ProviderReport {
                    provider,
                    root,
                    state: done,
                    reason: None,
                    files,
                });
            }
            Err(err) => {
                let mut report = skipped(provider, root, failure(&err));
                report.files = files;
                self.reports.push(report);
                self.first_failure.get_or_insert(err);
            }
        }
    }
}

/// Install for `named`, or for each provider whose home exists. Each
/// provider's receipt is committed once its files are handled, so a
/// provider that fails leaves the others recorded; the failing one is
/// reported skipped with its error, and the run fails only when every
/// provider did.
pub(super) fn install(ctx: &Ctx<'_>, named: &[Provider]) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let _hold = store.try_hold(LOCK)?.ok_or(Error::Busy)?;
    let mut tally = Tally::default();
    let failed = recover(ctx, named, &mut tally, Action::Install)?;
    let receipt = store.read_before_write()?.setup().all()?;
    let chosen: Vec<Provider> = if named.is_empty() {
        Provider::ALL.to_vec()
    } else {
        named.to_vec()
    };
    let mut ready = Vec::new();
    let mut refusals = Vec::new();
    for provider in chosen {
        if failed.contains(&provider) {
            continue;
        }
        let Some(target) = provider::target(ctx.state().env(), provider) else {
            refusals.push(format!("{}: HOME is not set", provider.title()));
            tally.reports.push(skipped(
                provider,
                PathBuf::new(),
                "HOME is not set".to_owned(),
            ));
            continue;
        };
        let recorded = recorded(&receipt, provider, &root_text(&target.root));
        let refusal = match Worktree::new(target.home.clone()).root_private() {
            Ok(None) if named.is_empty() => continue,
            Ok(None) => Some(format!("{} does not exist", target.home.display())),
            Ok(Some(_)) | Err(_) => guarded(&target.guarded)
                .or_else(|| provider::plugin_installed(&target, !recorded.is_empty())),
        };
        match refusal {
            Some(reason) => {
                refusals.push(format!("{}: {reason}", provider.title()));
                tally
                    .reports
                    .push(skipped(provider, target.root.clone(), reason));
            }
            None => ready.push((target, recorded)),
        }
    }
    if ready.is_empty() && failed.is_empty() {
        return Err(if refusals.is_empty() {
            Error::NoProvider
        } else {
            Error::Conflict(refusals.join("; "))
        });
    }

    for (target, recorded) in ready {
        let mut files = Vec::new();
        let installed = Decision::install(&target, recorded)
            .and_then(|decision| decision.start(ctx, target.provider, &mut files));
        tally.record(
            target.provider,
            target.root.clone(),
            installed,
            files,
            (ProviderState::Installed, install_steps),
        );
    }
    let Tally {
        mut reports,
        next,
        first_failure,
        succeeded,
    } = tally;
    if let Some(err) = first_failure.filter(|_| !succeeded) {
        return Err(err);
    }
    reports.sort_by_key(|report| report.provider);
    Ok(Outcome {
        action: Action::Install,
        providers: reports,
        next,
    })
}

/// Remove what setup installed for `named`, or for every provider the
/// receipt names. A root that is now a link or open to others is left
/// alone with its receipt; each root's receipt is committed once its files
/// are handled.
pub(super) fn remove(ctx: &Ctx<'_>, named: &[Provider]) -> Result<Outcome, Error> {
    let store = ctx.state().store();
    let _hold = store.try_hold(LOCK)?.ok_or(Error::Busy)?;
    let mut tally = Tally::default();
    let failed = recover(ctx, named, &mut tally, Action::Remove)?;
    let receipt = store.read_before_write()?.setup().all()?;
    let mut roots: BTreeSet<(Provider, String)> = BTreeSet::new();
    for row in &receipt {
        let Some(provider) = Provider::ALL
            .into_iter()
            .find(|known| known.name() == row.provider)
        else {
            continue;
        };
        if named.is_empty() || named.contains(&provider) {
            roots.insert((provider, row.root.clone()));
        }
    }
    let mut refusals = Vec::new();
    let any = !roots.is_empty() || !failed.is_empty();
    for (provider, root) in roots {
        let root_path = PathBuf::from(&root);
        let mut checked = vec![root_path.clone()];
        if let Some(target) = provider::target(ctx.state().env(), provider)
            && root_text(&target.root) == root
        {
            checked = target.guarded;
        }
        if let Some(reason) = guarded(&checked) {
            refusals.push(format!("{}: {reason}", provider.title()));
            tally.reports.push(skipped(provider, root_path, reason));
            continue;
        }
        let recorded = recorded(&receipt, provider, &root);
        let mut files = Vec::new();
        let removed = Decision::remove(provider, root_path.clone(), recorded)
            .and_then(|decision| decision.start(ctx, provider, &mut files));
        tally.record(
            provider,
            root_path,
            removed,
            files,
            (ProviderState::Removed, remove_steps),
        );
    }
    let Tally {
        mut reports,
        next,
        first_failure,
        succeeded,
    } = tally;
    // As install: the command fails only when every provider it had to
    // handle was refused or failed.
    if any && !succeeded {
        return Err(first_failure.unwrap_or_else(|| Error::Conflict(refusals.join("; "))));
    }
    reports.sort_by_key(|report| report.provider);
    Ok(Outcome {
        action: Action::Remove,
        providers: reports,
        next,
    })
}

/// Finish selected decisions before reading any published receipt. A
/// failed provider stays hidden and cannot start another decision.
fn recover(
    ctx: &Ctx<'_>,
    named: &[Provider],
    tally: &mut Tally,
    action: Action,
) -> Result<BTreeSet<Provider>, Error> {
    let pending = ctx.state().store().read_before_write()?.setup().pending()?;
    let mut failed = BTreeSet::new();
    for entry in pending {
        let provider = Provider::ALL
            .into_iter()
            .find(|known| known.name() == entry.provider)
            .ok_or_else(|| Error::Conflict("unknown provider in setup decision".into()))?;
        if !named.is_empty() && !named.contains(&provider) {
            continue;
        }
        match recovery::recover(ctx, provider, &entry) {
            Ok((Action::Remove, root, files)) if action == Action::Remove => tally.record(
                provider,
                root,
                Ok(()),
                files,
                (ProviderState::Removed, remove_steps),
            ),
            Ok(_) => {}
            Err(err) => {
                failed.insert(provider);
                let root = provider::target(ctx.state().env(), provider)
                    .map(|target| target.root)
                    .unwrap_or_default();
                tally.reports.push(skipped(provider, root, failure(&err)));
                tally.first_failure.get_or_insert(err);
            }
        }
    }
    Ok(failed)
}

/// A provider's failure as its report gives it: the code, then the message.
fn failure(err: &Error) -> String {
    format!("{}: {err}", err.code())
}

/// The receipt's rows for `provider` under `root`, by path.
fn recorded(receipt: &[Installed], provider: Provider, root: &str) -> BTreeMap<String, Installed> {
    receipt
        .iter()
        .filter(|row| row.provider == provider.name() && row.root == root)
        .map(|row| (row.path.clone(), row.clone()))
        .collect()
}

/// A provider left alone, and why.
fn skipped(provider: Provider, root: PathBuf, reason: String) -> ProviderReport {
    ProviderReport {
        provider,
        root,
        state: ProviderState::Skipped,
        reason: Some(reason),
        files: Vec::new(),
    }
}

/// A root as the receipt keys it.
fn root_text(root: &std::path::Path) -> String {
    root.display().to_string()
}

/// What is left after installing for `provider`: its MCP entry, which setup
/// never writes into another program's configuration, and a restart.
fn install_steps(provider: Provider) -> Vec<String> {
    let restart = format!("restart {} to load the canon skill", provider.title());
    match provider {
        Provider::Claude => vec![
            "claude mcp add --scope user canon -- canon mcp".to_owned(),
            restart,
        ],
        Provider::Codex => vec!["codex mcp add canon -- canon mcp".to_owned(), restart],
        Provider::Antigravity => vec![restart],
    }
}

/// What is left after removing for `provider`: the MCP entry its user added.
fn remove_steps(provider: Provider) -> Vec<String> {
    match provider {
        Provider::Claude => vec!["claude mcp remove --scope user canon".to_owned()],
        Provider::Codex => vec!["codex mcp remove canon".to_owned()],
        Provider::Antigravity => Vec::new(),
    }
}
