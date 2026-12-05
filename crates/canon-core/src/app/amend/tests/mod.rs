//! Unit tests of the `amend` app: the shape checks of a change, and the
//! restore after a write fails.

mod change;

#[cfg(unix)]
mod write;
