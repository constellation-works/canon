//! Defines one app per subject; imports composition, format, git, script and worktree.
//!
//! The apps: one per subject a user names on the command line.
//!
//! An app's public surface is its `Command`, `Outcome` and `Error` and one
//! `exec`, which forwards to the kit's chokepoint ([`cw_app::exec`]); the app
//! implements [`cw_app::App`] to say which commands are audited, how to run
//! one and what an outcome acted on. A flow loads from the store, decides
//! with the app's pure `rule`, and commits in one store write. There is no
//! `app/common`, `app/shared` or `app/util`: code two apps need goes to the
//! lower app.

pub mod adopt;

pub mod amend;

pub mod audit;

pub mod baseline;

pub mod certify;

pub mod due;

pub mod check;

pub mod fetch;

pub mod foresight;

pub mod health;

pub mod inbox;

pub mod init;

pub mod lint;

pub mod migrate;

pub mod reindex;

pub mod resolve;

pub mod setup;

pub mod status;

pub mod sync;

pub mod upkeep;
