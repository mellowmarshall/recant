//! The real `recant` binary (`CARGO_BIN_EXE_recant`), end to end (crate
//! README, Tests): the examples' run lines on both engines, `mir` and
//! `build` against the stage crates, `check` against recant-syntax's
//! renderings, `--opt` with and without the solver, and the usage errors
//! and exit codes; and the workspace's test tiers (`tiers`) and their work budgets
//! (`budgets`).

mod budgets;
mod diagnostics;
mod examples;
mod opt;
mod support;
mod tiers;
mod usage;
