//! Consolidated integration tests for `recant-lift`.

extern crate alloc;

#[path = "../support/mod.rs"]
mod support;
use support::ir;

#[path = "../support/aarch64_ir.rs"]
mod aarch64_ir;
#[path = "../support/aimed_decl_ir.rs"]
mod aimed_decl_ir;
#[path = "../support/aimed_ir.rs"]
mod aimed_ir;
#[path = "../support/aimed_meta_di_ir.rs"]
mod aimed_meta_di_ir;
#[path = "../support/aimed_meta_ir.rs"]
mod aimed_meta_ir;
#[path = "../support/aimed_meta_nodes_ir.rs"]
mod aimed_meta_nodes_ir;
/// `aes_call_src.rs`'s `crate::aes128`: the workloads' own, so its callers
/// run natively as written (#1026).
mod aes128 {
    pub use recant_workloads::aes128::{gmul, sbox};
}
#[path = "../support/aes_call_ir.rs"]
mod aes_call_ir;
#[path = "../support/aes_call_src.rs"]
mod aes_call_src;
#[allow(
    dead_code,
    reason = "near misses and mutants serve recant-smt and opt-in"
)]
#[path = "../support/aes_decrypt_ir.rs"]
mod aes_decrypt_ir;
#[allow(
    dead_code,
    reason = "near misses and mutants serve recant-smt and opt-in"
)]
#[path = "../support/aes_encrypt_ir.rs"]
mod aes_encrypt_ir;
#[path = "../support/aes_round_expand_ir.rs"]
mod aes_round_expand_ir;
#[path = "../support/arrays_recur_src.rs"]
mod arrays_recur_src;
#[path = "../support/beachhead_12_ir.rs"]
mod beachhead_12_ir;
#[path = "../support/clamp_r_ir.rs"]
mod clamp_r_ir;
#[path = "../support/const_args_edge.rs"]
mod const_args_edge;
#[path = "../support/cordic_ir.rs"]
mod cordic_ir;
#[path = "../support/deflate_dist_ir.rs"]
mod deflate_dist_ir;
#[path = "../support/edit.rs"]
mod edit;
#[path = "../support/fft_twiddle_ir.rs"]
mod fft_twiddle_ir;
#[path = "../support/grammar_ir.rs"]
mod grammar_ir;
#[path = "../support/harmonic_ir.rs"]
mod harmonic_ir;
#[path = "../support/key_gen_ir.rs"]
mod key_gen_ir;
#[path = "../support/limbs_ir.rs"]
mod limbs_ir;
#[path = "../support/locals_ir.rs"]
mod locals_ir;
#[path = "../support/locals_mutants.rs"]
mod locals_mutants;
#[path = "../support/low64_ir.rs"]
mod low64_ir;
#[path = "../support/mac_ir.rs"]
mod mac_ir;
#[path = "../support/mul_mod_ir.rs"]
mod mul_mod_ir;
#[path = "../support/mut_scalars_ir.rs"]
mod mut_scalars_ir;
#[path = "../support/names_ir.rs"]
mod names_ir;
#[path = "../support/passes.rs"]
mod passes;
#[path = "../support/phi_order_ir.rs"]
mod phi_order_ir;
#[path = "../support/pid_fft_ir.rs"]
mod pid_fft_ir;
#[path = "../support/pid_new_ir.rs"]
mod pid_new_ir;
#[path = "../support/pid_quant_ret_ir.rs"]
mod pid_quant_ret_ir;
#[path = "../support/pid_quant_ret_near.rs"]
mod pid_quant_ret_near;
#[path = "../support/pid_step_ir.rs"]
mod pid_step_ir;
#[path = "../support/q16_div_ir.rs"]
mod q16_div_ir;
#[path = "../support/q16_hypot_ir.rs"]
mod q16_hypot_ir;
#[path = "../support/q16_round_div_ir.rs"]
mod q16_round_div_ir;
#[path = "../support/q16_round_div_near.rs"]
mod q16_round_div_near;
#[path = "../support/q16_round_shift_ir.rs"]
mod q16_round_shift_ir;
#[path = "../support/q16_sqrt_ir.rs"]
mod q16_sqrt_ir;
#[path = "../support/qgemm_lcg_ir.rs"]
mod qgemm_lcg_ir;
#[path = "../support/qmatrix_fit_ir.rs"]
mod qmatrix_fit_ir;
#[path = "../support/qtensor_new_ir.rs"]
mod qtensor_new_ir;
#[path = "../support/round_sat_ir.rs"]
mod round_sat_ir;
#[path = "../support/rules_ir.rs"]
mod rules_ir;
#[path = "../support/shift_loop.rs"]
mod shift_loop;
#[path = "../support/stores_ir.rs"]
mod stores_ir;
#[path = "../support/suite.rs"]
mod suite;
#[path = "../support/suite_vectors.rs"]
mod suite_vectors;
#[path = "../support/tables_ir.rs"]
mod tables_ir;
#[path = "../support/target32_ir.rs"]
mod target32_ir;
#[path = "../support/text_ir.rs"]
mod text_ir;
#[path = "../support/token_ir.rs"]
mod token_ir;
#[allow(dead_code, reason = "the checker's refusals serve recant-smt")]
#[path = "../support/two64_div_ir.rs"]
mod two64_div_ir;
#[allow(dead_code, reason = "the checker's refusals serve recant-smt")]
#[path = "../support/two64_ir.rs"]
mod two64_ir;
#[path = "../support/x25519_ir.rs"]
mod x25519_ir;
#[path = "../support/xcorr_direct_ir.rs"]
mod xcorr_direct_ir;
#[path = "../support/xcorr_ir.rs"]
mod xcorr_ir;

mod aarch64;
mod aes_call;
mod aes_decrypt;
mod aes_encrypt;
mod aes_round_expand;
mod alloca_arrays;
mod arrays;
mod beachhead_12;
mod bounded_recur;
mod conv_qcnn;
#[path = "../support/conv_qcnn_ir.rs"]
mod conv_qcnn_ir;
#[path = "../support/conv_qcnn_near.rs"]
mod conv_qcnn_near;
mod cordic;
mod counted;
mod default_target;
mod deflate_dist;
mod divisions;
mod erase;
mod fft_twiddle;
mod fir_filter;
#[path = "../support/fir_filter_ir.rs"]
mod fir_filter_ir;
mod fir_filter_loop;
mod fir_reset;
#[path = "../support/fir_reset_ir.rs"]
mod fir_reset_ir;
#[path = "../support/fir_reset_near.rs"]
mod fir_reset_near;
#[path = "../support/fir_reset_near_body.rs"]
mod fir_reset_near_body;
#[path = "gaps.rs"]
mod gaps_tests;
mod grammar;
mod harmonic;
mod iir_push;
#[path = "../support/iir_push_ir.rs"]
mod iir_push_ir;
#[path = "../support/iir_push_near.rs"]
mod iir_push_near;
#[path = "../support/iir_push_near_guard.rs"]
mod iir_push_near_guard;
mod inv_sbox;
mod kernels;
mod key_gen;
mod limbs;
#[cfg(feature = "opt-in")]
mod llvm_as;
mod locals;
mod low64;
mod lowerings;
mod mac;
mod mul_mod;
mod mut_scalars;
mod names;
mod output_quant;
#[path = "../support/output_quant_ir.rs"]
mod output_quant_ir;
#[path = "../support/output_quant_near.rs"]
mod output_quant_near;
mod pid_fft;
mod pid_new;
mod pid_quant_ret;
mod pid_step;
mod pure_fold;
mod pure_fold_bitwise;
mod q16_div;
mod q16_hypot;
mod q16_round_div;
mod q16_round_shift;
mod q16_sqrt;
mod qconv_at;
#[path = "../support/qconv_at_ir.rs"]
mod qconv_at_ir;
mod qgemm_lcg;
mod qmatrix_fit;
mod qtensor_new;
mod quant;
#[path = "../support/quant_ir.rs"]
mod quant_ir;
mod r1_soundness;
mod refused;
mod round_sat;
mod sha256;
#[path = "../support/sha256_ir.rs"]
mod sha256_ir;
mod shifts;
mod slices;
#[cfg(feature = "opt-in")]
mod slices_bend;
mod slices_ptr;
mod stack;
mod stores;
mod suite_golden;
mod suite_tests;
mod tables;
mod target32;
mod target32_machines;
#[cfg(feature = "opt-in")]
mod target32_machines_live;
mod thumbv7em;
#[path = "../support/thumbv7em_ir.rs"]
mod thumbv7em_ir;
mod trips;
mod trips_odd;
mod trips_rem;
mod two64;
mod two64_div;
mod two64_mul;
mod wavelet;
mod wide128;
mod x25519;
mod xcorr_direct;
mod xcorr_fft_len;
