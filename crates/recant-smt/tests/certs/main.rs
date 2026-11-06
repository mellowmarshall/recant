//! recant-smt on the real programs (crate README, Tests). The tests that
//! run the solver are `#[ignore]`: run them with `--ignored` once
//! scripts/smt/setup.sh has fetched Z3.

mod backend;
mod cache;
mod checker;
mod constant;
mod consume;
mod costing;
mod egraph;
mod egraph_certs;
mod encoder;
mod flows;
mod folds;
mod gaps;
mod lift_checker;
mod lift_div;
mod lift_euclid;
mod lift_loops;
mod lift_newton;
mod lift_sim;
mod lift_steps;
mod lift_summary;
mod long_calls;
mod lower;
mod optimized;
mod pisa;
mod proofs;
mod refused;
mod ret_reader;
mod rewrite;
mod rules;
mod segments;
mod sim;
mod structural;
mod suite;
mod support;
mod words;
