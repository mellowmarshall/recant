//! The real `recant` binary (`CARGO_BIN_EXE_recant`), end to end (crate
//! README, Tests): the examples' run lines on both engines, `mir` and
//! `build` against the stage crates, `check` against recant-syntax's
//! renderings, and the usage errors and exit codes.

mod diagnostics;
mod examples;
mod support;
mod usage;
