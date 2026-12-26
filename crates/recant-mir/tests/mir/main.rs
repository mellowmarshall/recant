//! Consolidated integration tests for `recant-mir`.

#[path = "../support/mod.rs"]
mod support;

mod cost_bounds;
mod cost_projection;
mod cost_window;
#[cfg(feature = "opt-in")]
mod differential;
mod joint_cost;
mod malformed;
mod memory;
mod park;
mod park_env;
mod programs;
mod recheck;
mod target_cost;
mod trace;
mod values;
mod wf_links;
