#![doc = "Real program certificates. Run the Z3 proofs with `--ignored` after scripts/smt/setup.sh."]

// `sha256_rv32` reads the workload's own source (`alloc::vec::Vec`).
extern crate alloc;

// The test harness starts the tests in the order of their names, so the
// published algorithms' tests, the solver suite's longest (#288), are in
// the module whose name sorts first, so they start first (before #288
// they started last and ran alone at the end of the suite).
mod aarch64;
#[cfg(feature = "opt-in")]
mod aes_decrypt;
#[cfg(feature = "opt-in")]
mod aes_encrypt;
mod aes_round_expand;
mod algorithms;
// #1026's tests sort after the published algorithms' (a module name
// after `algorithms`), and `-- aes_call` still selects them
mod arrays;
mod arx256;
mod backend;
mod backend_andn;
mod backend_backward_ends;
mod backend_backward_sim;
mod backend_backward_stops;
mod backend_call_links;
mod backend_call_transfers;
mod backend_cancel;
mod backend_cond_xordiff;
mod backend_disjoint_or;
mod backend_far_join;
mod backend_far_sim;
mod backend_flow_pair;
mod backend_flow_park;
mod backend_kernel;
mod backend_memory;
mod backend_memory_effect;
mod backend_memory_flow;
mod backend_memory_near;
mod backend_memory_rules;
mod backend_memory_sim;
mod backend_memory_sim_near;
mod backend_memory_stop;
mod backend_pow2_guard;
mod backend_range;
mod backend_range_called;
mod backend_range_closed;
mod backend_range_expr;
mod backend_shift;
mod backend_split;
mod backend_wide_stop;
mod backend_zero;
mod backend_zero_kernels;
mod beachhead_12;
mod cache;
mod cert_lock;
mod cgen;
mod chacha20_block_rv32;
#[cfg(feature = "opt-in")]
mod chacha20_reg;
mod checker;
mod clauses;
mod constant;
mod consume;
#[cfg(feature = "opt-in")]
mod conv_qcnn;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/conv_qcnn_ir.rs"]
mod conv_qcnn_ir;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/conv_qcnn_near.rs"]
mod conv_qcnn_near;
#[cfg(feature = "opt-in")]
mod cordic;
mod costing;
mod crc32_rv32;
#[cfg(feature = "opt-in")]
mod deflate_dist;
mod ed2027;
mod egraph;
mod egraph_certs;
mod encoder;
#[cfg(feature = "opt-in")]
mod fft_twiddle;
#[cfg(feature = "opt-in")]
mod fir_filter;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/fir_filter_ir.rs"]
mod fir_filter_ir;
#[cfg(feature = "opt-in")]
mod fir_filter_loop;
#[cfg(feature = "opt-in")]
mod fir_reset;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/fir_reset_ir.rs"]
mod fir_reset_ir;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/fir_reset_near.rs"]
mod fir_reset_near;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/fir_reset_near_body.rs"]
mod fir_reset_near_body;
mod flows;
mod folds;
mod gaps;
mod grammar;
#[cfg(feature = "opt-in")]
mod harmonic;
mod iir_push;
#[path = "../../../recant-lift/tests/support/iir_push_ir.rs"]
mod iir_push_ir;
#[path = "../../../recant-lift/tests/support/iir_push_near.rs"]
mod iir_push_near;
#[path = "../../../recant-lift/tests/support/iir_push_near_guard.rs"]
mod iir_push_near_guard;
mod inline_near;
#[cfg(feature = "opt-in")]
mod inv_sbox;
mod invert_memory;
mod joins;
mod key_gen;
mod ranges_path;
#[cfg(feature = "opt-in")]
pub(crate) use aes_round_expand::aes_round_expand_ir;
pub(crate) use key_gen::key_gen_ir;
pub(crate) use support::ir;
#[cfg(feature = "opt-in")]
pub(crate) use support::pid_fft_ir;
mod lift_checker;
mod lift_checker_cases;
mod lift_ctpop;
mod lift_div;
mod lift_div_bound;
mod lift_div_effect;
#[cfg(feature = "opt-in")]
mod lift_div_sweep;
mod lift_erase;
#[cfg(feature = "opt-in")]
mod lift_euclid;
mod lift_funnel;
mod lift_loop_crc;
#[cfg(feature = "opt-in")]
mod lift_loop_crc_byte;
#[cfg(feature = "opt-in")]
mod lift_loop_crc_cases;
mod lift_loop_down;
mod lift_loops;
mod lift_loops_cases;
mod lift_mem_opt;
mod lift_newton;
mod lift_rotations_cases;
mod lift_shift;
mod lift_sim;
mod lift_sim_tops;
mod lift_steps;
mod lift_summary;
#[cfg(feature = "opt-in")]
mod lift_trips;
mod lift_trips_whole;
#[cfg(feature = "opt-in")]
mod lift_wavelet;
#[cfg(feature = "opt-in")]
mod limbs;
mod locals;
mod long_calls;
mod low64;
mod lower;
#[cfg(feature = "opt-in")]
mod lower_bend_helpers;
mod lower_memory;
#[cfg(feature = "opt-in")]
mod mac;
mod mem_reader;
#[cfg(feature = "opt-in")]
mod mul_mod;
mod mut_scalars;
mod names;
mod netlist;
mod ops_signed_lemmas;
#[cfg(feature = "opt-in")]
mod ops_signed_split;
mod optimized;
#[cfg(feature = "opt-in")]
mod output_quant;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/output_quant_ir.rs"]
mod output_quant_ir;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/output_quant_near.rs"]
mod output_quant_near;
mod pebble;
mod pebble_calibrated;
#[cfg(feature = "opt-in")]
mod pid_fft;
#[cfg(feature = "opt-in")]
mod pid_new;
#[cfg(feature = "opt-in")]
mod pid_quant_ret;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/pid_quant_ret_ir.rs"]
mod pid_quant_ret_ir;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/pid_quant_ret_near.rs"]
mod pid_quant_ret_near;
mod pid_step;
mod pisa;
mod proofs;
mod pure_fold_bitwise;
mod q16_div;
pub(crate) use q16_div::q16_div_ir;
#[cfg(feature = "opt-in")]
mod q16_hypot;
mod q16_round_div;
#[path = "../../../recant-lift/tests/support/q16_round_div_ir.rs"]
mod q16_round_div_ir;
#[path = "../../../recant-lift/tests/support/q16_round_div_near.rs"]
mod q16_round_div_near;
#[cfg(feature = "opt-in")]
mod q16_round_shift;
#[cfg(feature = "opt-in")]
mod q16_sqrt;
#[cfg(feature = "opt-in")]
mod qconv_at;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/qconv_at_ir.rs"]
mod qconv_at_ir;
#[cfg(feature = "opt-in")]
mod qgemm_lcg;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/qgemm_lcg_ir.rs"]
mod qgemm_lcg_ir;
#[cfg(feature = "opt-in")]
mod qmatrix_fit;
#[cfg(feature = "opt-in")]
mod qtensor_new;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/qtensor_new_ir.rs"]
mod qtensor_new_ir;
#[cfg(feature = "opt-in")]
mod quant;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/quant_ir.rs"]
mod quant_ir;
#[cfg(feature = "opt-in")]
mod quant_whole;
mod refused;
mod ret_reader;
mod rewrite;
mod rewrite_frame;
#[cfg(feature = "opt-in")]
mod round_sat;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/round_sat_ir.rs"]
mod round_sat_ir;
mod rules;
#[path = "aes_call.rs"]
mod scall_aes_call;
mod scall_domain;
mod sched;
mod sched_live;
mod segments;
mod select_cswap;
#[cfg(feature = "opt-in")]
mod sha256;
mod sha256_rv32;
mod sha256_rv32_near;
mod sim;
mod sim_backend_blocks;
mod slices;
mod slices_near;
mod slices_pad;
mod slices_ptr;
mod slices_ptr_near;
mod spatial_l13;
mod spatial_prog;
mod spec;
mod spec_arrays;
mod spec_calls;
mod spec_loops;
mod stores;
mod stores_narrow_near;
mod stores_poison;
mod stores_rmw;
mod stores_sim;
mod stores_sim_poison;
mod stores_struct;
mod struct_widths;
mod structural;
mod support;
mod tables;
mod tables_pad;
mod target32;
#[cfg(feature = "opt-in")]
mod target32_claims;
#[cfg(feature = "opt-in")]
mod target32_claims_route;
#[cfg(feature = "opt-in")]
mod target32_fold;
#[cfg(feature = "opt-in")]
mod target32_phi;
#[cfg(feature = "opt-in")]
mod target32_zext;
mod thumbv7em;
mod two64;
mod two64_div;
mod two64_mul;
mod two64_whole;
mod wide128;
mod wide_lanes;
mod word_shifts;
mod word_shifts_spec;
mod words;
mod x25519;
#[cfg(feature = "opt-in")]
mod xcorr_direct;
#[cfg(feature = "opt-in")]
#[path = "../../../recant-lift/tests/support/xcorr_direct_ir.rs"]
mod xcorr_direct_ir;
#[cfg(feature = "opt-in")]
mod xcorr_fft_len;
