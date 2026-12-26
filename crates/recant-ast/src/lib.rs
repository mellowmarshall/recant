#![doc = "Parser-free Recant core syntax, contracts, diagnostics and execution terms."]
mod arithmetic;
pub mod ast;
pub mod check;
mod contract_entry;
pub mod contracts;
pub mod corebend;
pub mod diag;
mod diag_codes;
mod diag_codes_ext;
mod diag_hints;
pub mod lower;
pub mod runs;
pub mod span;
