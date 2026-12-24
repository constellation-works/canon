//! `adopt --list`: read the declared canon, or the one at a given URL when
//! nothing is declared yet, and say what it offers. The repository and the
//! data directory are only read, without a lock: a canon with no mirror is
//! refused, not fetched (STD-01 R31).

use std::path::PathBuf;

use super::{Error, Outcome, canon, rule};
use crate::app::fetch::{self, conflict, declared};
use crate::app::sync::Refusal as CanonRefusal;
use crate::composition::Ctx;
use crate::format::adopt::Refusal;
use crate::worktree::Worktree;

/// List the standards of the canon `canon.toml` at `root` declares, or of
/// the one at `url` when it declares none.
///
/// # Errors
///
/// [`Error`] when the declaration cannot be read or names another canon than
/// `url`, and when the canon has no mirror or cannot be read.
pub(super) fn list(ctx: &Ctx<'_>, root: PathBuf, url: Option<String>) -> Result<Outcome, Error> {
    let (url, standards) = match declared(&Worktree::new(root.clone()))? {
        Ok(declared) => {
            if let Some(refusal) = conflict(&declared.adopt.canon, url)? {
                return Err(Error::Canon {
                    root,
                    refusal: Box::new(CanonRefusal::Declaration(refusal)),
                    fetched: None,
                });
            }
            (declared.adopt.canon, declared.adopt.standards)
        }
        Err(fetch::Refusal::NotDeclared) => match url {
            Some(url) => (url, Vec::new()),
            None => {
                return Err(Error::Refused {
                    root,
                    refusal: Refusal::NotDeclared,
                });
            }
        },
        Err(
            refusal @ (fetch::Refusal::Config(_)
            | fetch::Refusal::Declaration { .. }
            | fetch::Refusal::OtherCanon { .. }
            | fetch::Refusal::NoDataDir),
        ) => {
            return Err(Error::Canon {
                root,
                refusal: Box::new(CanonRefusal::Declaration(refusal)),
                fetched: None,
            });
        }
    };
    let head = canon::stored(ctx, &root, &url)?;
    Ok(Outcome::Listed {
        root,
        url,
        standards: rule::offered(&head.canon, &head.tree, &standards),
        name: head.canon.name,
        commit: head.commit,
    })
}
