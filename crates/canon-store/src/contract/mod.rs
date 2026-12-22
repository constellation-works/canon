//! Defines persisted record shapes; imports no sibling modules.
//!
//! Record shapes: what the store persists and what reads return.
//!
//! Type definitions only, each with the constructor or parser that enforces
//! its own invariant, serde and `Display`. No function here decides anything
//! about two records, reads the clock or touches a file
//! (`scripts/check-dependency-direction.sh`).

mod inbox;
mod setup;
mod wire;

pub use inbox::{
    Cite, Draft, InboxError, Item, ItemId, Kind, Line, Pin, RuleRef, Said, State, StateName, StdId,
    Text,
};
pub use setup::{Installed, PendingSetup};
pub(crate) use wire::parse_item_time;
pub use wire::{WireItem, item_time};

#[cfg(test)]
mod tests;
