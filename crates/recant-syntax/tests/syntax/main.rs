//! Consolidated integration tests for `recant-syntax`.

#[path = "../support/cases.rs"]
mod cases;
#[path = "../support/json.rs"]
mod json;

mod arrays;
mod attrs;
mod bend;
mod budget_attrs;
mod cli;
mod codes;
mod contracts;
mod core_terms;
mod derived_ops;
mod edition;
mod examples;
mod expressions;
mod fuzz;
mod grammar;
mod if_exit;
mod imports;
mod laws;
mod lexical;
mod limits;
mod loop_specs;
mod malformed;
mod manifest;
mod nested_structs;
mod readme;
mod recovery;
mod runs;
mod scoped;
mod secret;
mod secret_calls;
mod signed;
mod spans;
mod structs;
mod systems_lang;
mod types;
mod with_refusals;
mod with_uncompute;

mod wide_language;

mod multi_dim;
