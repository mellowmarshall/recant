//! Consolidated integration tests for `recant-mir`.

#[path = "../support/mod.rs"]
mod support;

mod cost_window;
mod differential;
mod joint_cost;
mod malformed;
mod memory;
mod park;
mod park_env;
mod programs;
mod recheck;
mod trace;
mod values;
mod wf_links;
