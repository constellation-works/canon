//! Unit tests of the `amend` app: the shape checks of a change, what a
//! conversion reads from *Applies to*, and the restore after a write fails.

mod change;
mod convert;
mod gap;
mod shape;
#[cfg(unix)]
mod write;
