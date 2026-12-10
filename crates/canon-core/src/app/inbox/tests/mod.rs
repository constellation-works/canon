//! Unit tests for the inbox app, one file per source file (STD-02 R19).

mod backend;

mod draft;

mod file;

mod import;

mod read;

mod redact;

mod resolve;

mod rule;

#[cfg(unix)]
mod write;
