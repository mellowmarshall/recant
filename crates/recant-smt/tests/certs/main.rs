//! recant-smt on the real programs (crate README, Tests). The tests that
//! run the solver are `#[ignore]`: run them with `--ignored` once
//! scripts/smt/setup.sh has fetched Z3.

// The test harness starts the tests in the order of their names, so the
// published algorithms' tests, the solver suite's longest (#288), are in
// the module whose name sorts first, so they start first (before #288
// they started last and ran alone at the end of the suite).
mod algorithms;
mod arrays;
mod backend;
mod backend_backward_ends;
mod backend_backward_sim;
mod backend_backward_stops;
mod backend_call_links;
mod backend_call_transfers;
mod backend_far_join;
mod backend_far_sim;
mod backend_kernel;
mod backend_memory;
mod backend_memory_effect;
mod backend_memory_flow;
mod backend_memory_near;
mod backend_memory_rules;
mod backend_memory_sim;
mod backend_memory_sim_near;
mod backend_memory_stop;
mod backend_split;
mod cache;
mod checker;
mod clauses;
mod constant;
mod consume;
mod costing;
mod egraph;
mod egraph_certs;
mod encoder;
mod flows;
mod folds;
mod gaps;
mod invert_memory;
mod lift_checker;
mod lift_div;
mod lift_div_sweep;
mod lift_euclid;
mod lift_loops;
mod lift_newton;
mod lift_shift;
mod lift_sim;
mod lift_steps;
mod lift_summary;
mod lift_trips;
mod lift_trips_whole;
mod locals;
mod long_calls;
mod low64;
mod lower;
mod lower_memory;
mod mem_reader;
mod optimized;
mod pisa;
mod proofs;
mod refused;
mod ret_reader;
mod rewrite;
mod rules;
mod segments;
mod sim;
mod slices;
mod slices_near;
mod slices_ptr;
mod slices_ptr_near;
mod stores;
mod stores_narrow_near;
mod stores_poison;
mod stores_rmw;
mod stores_sim;
mod stores_sim_poison;
mod stores_struct;
mod structural;
mod support;
mod tables;
mod two64;
mod two64_div;
mod two64_mul;
mod two64_whole;
mod words;
