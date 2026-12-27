//! CLI self-hosted Stage-1 compiler integration tests.

#[allow(dead_code)]
#[path = "../common/cgen_helpers.rs"]
mod cgen_helpers;
mod selfhost;
#[cfg(feature = "opt-in")]
mod selfhost_aparams;
#[cfg(feature = "opt-in")]
mod selfhost_array_reads;
#[cfg(feature = "opt-in")]
mod selfhost_budget;
#[cfg(feature = "opt-in")]
mod selfhost_budget_classes;
#[cfg(feature = "opt-in")]
mod selfhost_bytes;
mod selfhost_cache;
#[cfg(feature = "opt-in")]
mod selfhost_cagg;
#[cfg(feature = "opt-in")]
mod selfhost_casts;
#[cfg(feature = "opt-in")]
mod selfhost_cfn;
#[cfg(feature = "opt-in")]
mod selfhost_cfn_rec;
#[cfg(feature = "opt-in")]
mod selfhost_cgen;
#[cfg(feature = "opt-in")]
mod selfhost_cgen_fn;
#[cfg(feature = "opt-in")]
mod selfhost_cgen_infer;
#[cfg(feature = "opt-in")]
mod selfhost_cloop;
#[cfg(feature = "opt-in")]
mod selfhost_const_exprs;
#[cfg(feature = "opt-in")]
mod selfhost_consts;
#[cfg(feature = "opt-in")]
mod selfhost_contracts;
#[cfg(feature = "opt-in")]
mod selfhost_crec;
mod selfhost_emit;
#[cfg(feature = "opt-in")]
mod selfhost_enums;
#[cfg(feature = "opt-in")]
mod selfhost_expr_match;
#[cfg(feature = "opt-in")]
mod selfhost_generics_traits;
#[cfg(feature = "opt-in")]
mod selfhost_generics_traits_neg;
#[cfg(feature = "opt-in")]
mod selfhost_gimpl;
#[cfg(feature = "opt-in")]
mod selfhost_idxarg;
#[cfg(feature = "opt-in")]
mod selfhost_impl;
#[cfg(feature = "opt-in")]
mod selfhost_imports;
#[cfg(feature = "opt-in")]
mod selfhost_limits;
#[cfg(feature = "opt-in")]
mod selfhost_limits_parity;
#[cfg(feature = "opt-in")]
mod selfhost_main_bugs;
#[cfg(feature = "opt-in")]
mod selfhost_match;
#[cfg(feature = "opt-in")]
mod selfhost_mempark;
mod selfhost_modern;
#[cfg(feature = "opt-in")]
mod selfhost_params;
#[cfg(feature = "opt-in")]
mod selfhost_rcasts;
#[cfg(feature = "opt-in")]
mod selfhost_rec_ed27;
#[cfg(feature = "opt-in")]
mod selfhost_records;
#[cfg(feature = "opt-in")]
mod selfhost_recursion;
#[cfg(feature = "opt-in")]
mod selfhost_scalar_match;
mod selfhost_secret;
#[cfg(feature = "opt-in")]
mod selfhost_secret_matrix;
#[cfg(feature = "opt-in")]
mod selfhost_simd_fixed_law;
#[cfg(feature = "opt-in")]
mod selfhost_simd_fixed_law_neg;
#[cfg(feature = "opt-in")]
mod selfhost_slice_bounds;
#[cfg(feature = "opt-in")]
mod selfhost_slices;
#[cfg(feature = "opt-in")]
mod selfhost_strided_loops;
#[cfg(feature = "opt-in")]
mod selfhost_swaps;
#[cfg(feature = "opt-in")]
mod selfhost_types;
#[cfg(feature = "opt-in")]
mod selfhost_vis_eff;
#[cfg(feature = "opt-in")]
mod selfhost_wide;
#[cfg(feature = "opt-in")]
mod selfhost_wide_loops;
#[cfg(feature = "opt-in")]
mod selfhost_with;
#[cfg(feature = "opt-in")]
mod selfhost_with_scalar;
#[allow(dead_code)]
#[path = "../common/support.rs"]
mod support;
