//! The Recant v0 surface syntax, slice 1 (issue #110; reference:
//! spec/lang/README.md).
//!
//! spec/lang/grammar.ebnf is the one authored source of the syntax. The
//! generator ([`tablegen`], run by `scripts/generate/all.sh`) compiles it into
//! [`grammar`]: the productions as data, the terminal table and a constant
//! for every terminal. The [`engine`] runs those productions over characters
//! ([`lexer`]) and tokens ([`parse`](mod@parse)); no Rust table restates a
//! keyword, operator, production or expression level. The reading rules
//! EBNF cannot state (the start and token-class productions, the
//! longest-token rule, literal radixes, statement roles, left grouping, the
//! depth limit) are in the code; spec/lang/README.md lists them.
//!
#![doc = "The parser recovers at statement and procedure boundaries to report independent errors."]
#![doc = "Every token and AST node has a byte [`recant_ast::span`]. [`recant_ast::diag::CODES`]"]
#![doc = "assigns stable codes and fix hints. [`render`] formats diagnostics for people and as JSON."]
#![doc = "[`laws`] maps the built-in laws L1 to L13 to their diagnostic codes."]
//!
//! [`recant_ast::check`] is core.bend's static well-formedness `wf` on the named
//! program, reporting every violation, [`print`](mod@print) writes a program back as source, and [`recant_ast::lower`] writes
//! it as core.bend terms. [`recant_ast::runs`] reads a program's stated results (its
//! `// run:` lines) and [`recant_ast::corebend`] runs lowered programs on core.bend's
//! `exec` in Bend 2, for the real-tool tests. [`contracts`] reads a
//! procedure's `requires`/`ensures` clauses and erases them from the
//! program, keeping them for the prover; [`attrs`] does the same for a
//! procedure's `#[deny(thermodynamic_loss)]`.

mod array_len;
mod arrays;
mod assoc_const_check;
mod assoc_consts;
pub mod attrs;
mod borrow;
mod branch_tokens;
mod bulk_ops;
mod callgraph;
pub mod cleanup;
mod cleanup_const_let;
mod cleanup_else;
mod cleanup_local;
mod cleanup_mut;
mod cleanup_rotate;
mod cleanup_swaps;
mod cleanup_v4;
mod cleanup_v5;
mod cleanup_v6;
mod cleanup_widths;
mod composite_places;
mod composite_swaps;
mod const_array_loops;
mod const_array_lut;
mod const_arrays;
mod const_division;
mod const_enum_check;
mod const_enum_eval;
mod const_enum_match;
mod const_enum_types;
mod const_eq;
mod const_expr;
mod const_fixed;
mod const_fold;
pub mod const_typed;
pub mod const_values;
mod const_word;
mod contract_consts;
pub mod contracts;
mod contracts_parse;
mod contracts_read;
mod contracts_template;
mod derived_ops;
pub mod doc_surface;
pub mod ebnf;
mod ed2027_angles;
mod ed2027_fixed;
mod ed2027_law;
mod ed2027_lower;
mod ed2027_parse;
mod ed2027_simd;
pub mod edition;
pub mod engine;
mod enum_operands;
mod enums;
mod file_context;
mod fixed_lower;
mod if_reads;
mod law_check;
mod record_array_host;
mod record_array_ops;
mod record_arrays;
mod simd_calls;
mod simd_lower;
pub mod tablegen;
#[rustfmt::skip]
pub mod grammar;
mod expression_match;
mod for_loops;
mod frames;
pub mod host_enums;
pub mod host_layout;
mod host_layout_records;
mod if_exit;
mod imports;
mod imports_decls;
mod imports_identity;
mod imports_load;
mod imports_path;
mod imports_path_keys;
mod imports_payloads;
mod imports_span;
mod imports_within;
mod indexed_borrows;
mod indexed_calls;
mod indexed_disjoint;
pub mod laws;
pub mod levels;
pub mod lexer;
mod literals;
mod local_arrays;
mod local_records;
mod loop_spec;
pub mod manifest;
mod match_arm_guard;
mod match_indexed;
mod match_patterns;
mod match_stmt;
mod param_homes;
mod params;
pub mod parse;
pub mod pegcheck;
pub mod phases;
pub mod pkg;
pub mod pkg_dep;
mod pkg_fetch;
pub mod pkg_lock;
mod pkg_sha256;
pub mod print;
mod read;
mod read_bytes;
mod read_decl;
mod read_expr;
mod read_operators;
mod read_stmt;
mod read_with;
pub mod render;
mod resolve;
mod resolve_path;
mod retag;
mod retag_indexed;
mod scalar_match;
mod scalar_match_condition;
mod scoped;
mod scoped_map;
mod secret;
mod shift_amount;
mod signed;
mod slice_calls;
mod slice_check;
mod slice_read;
pub mod spatial;
mod spatial_calls;
mod spatial_check;
mod spatial_lower;
mod spatial_moves;
mod spatial_parse;
mod spatial_schedule;
mod specialize;
mod strided_loops;
mod strided_range;
mod structs;
mod structs_args;
mod structs_instance;
mod typecheck;
mod typecheck_cmp;
mod typecheck_stmt;
mod types;
mod wide64;
mod wide_contract;
mod wide_expr;
mod wide_lane;
mod wide_places;
mod wide_stmt;
mod with_invert;
mod with_uncompute;

pub use const_fold::{FoldConfig, FoldReport, fold_program, parse_file_folded, parse_folded};
pub use imports_path::{
    resolve_import, resolve_import_with_manifest, resolve_import_with_manifest_offline,
    resolve_import_with_manifest_overlay, stdlib_roots,
};
pub use literals::decode_byte_string;
pub use parse::{
    ParseParallelConfig, parse, parse_batch_parallel, parse_file, parse_file_checked_with_config,
    parse_file_snapshot_with_config, parse_file_with_config,
};

/// Parse `src` and run the static check: the program, or every diagnostic.
/// A program with a lexical or syntax error is not checked.
pub fn parse_checked(
    src: &str,
) -> Result<recant_ast::ast::Program, Vec<recant_ast::diag::Diagnostic>> {
    let p = parse(src)?;
    recant_ast::check::check(&p)?;
    Ok(p)
}

/// Parse `src` as the file at `path` (resolving relative `import`s) and run
/// the static check.
pub fn parse_file_checked(
    path: &std::path::Path,
    src: &str,
) -> Result<recant_ast::ast::Program, Vec<recant_ast::diag::Diagnostic>> {
    parse_file_checked_with_config(path, src, ParseParallelConfig::default())
}

mod imports_alias;
mod tuples;
mod type_alias;

mod const_generics;
mod const_generics_check;
mod const_generics_infer;
mod record_array_alias;

mod impl_methods;
mod method_calls;

mod const_generic_impls;
mod const_generic_index;
mod const_generic_patterns;
mod const_generic_procs;
mod const_generic_scope;
mod const_generic_types;
mod enum_records;

mod read_ops;

mod specialize_holes;
mod specialize_names;
mod specialize_subst;

mod multi_dim;

mod casts;
mod const_casts;
mod const_operators;
mod contract_wrap;
mod narrow_wrap;

mod const_assert;
mod const_assignment_ops;
mod const_fn;
mod const_fn_array_builtins;
mod const_fn_array_check;
mod const_fn_array_combinator_types;
mod const_fn_array_combinators;
mod const_fn_array_ops;
mod const_fn_array_order;
mod const_fn_array_transpose;
mod const_fn_arrays;
mod const_fn_bindings;
mod const_fn_builtins;
mod const_fn_calls;
mod const_fn_eval;
mod const_fn_from_bytes;
mod const_fn_generic_types;
mod const_fn_generics;
mod const_fn_int_builtins;
mod const_fn_int_exact;
mod const_fn_int_math;
mod const_fn_int_overflow;
mod const_fn_int_pow_div;
mod const_fn_int_shifts;
mod const_fn_int_sign_cast;
mod const_fn_int_signed;
mod const_fn_int_widening;
mod const_fn_iter;
mod const_fn_iter_eval;
mod const_fn_match;
mod const_fn_parse;
mod const_fn_pattern;
mod const_fn_range_blocks;
mod const_fn_range_bounds;
mod const_fn_scalar;
mod const_fn_seq_ascii;
mod const_if_let;
mod const_impl_calls;
mod const_impl_fns;
mod const_impl_templates;
mod const_value_check;
mod const_value_eval;
mod const_value_expr;

mod const_fn_check;

mod imports_exports;

mod const_fn_records;
mod const_postfix;
mod const_record_eval;
mod const_record_types;
mod const_records;

mod const_record_reads;

mod const_record_ops;

mod const_fn_types;

mod composite_init;
mod composite_init_values;
mod composite_local_lower;

mod const_call_values;
mod effects;
mod effects_infer;
mod effects_parse;
mod mono_build;
mod mono_parse;
mod mono_types;
mod mono_unify;
mod trait_check;
mod trait_solve;
mod traits;
mod traits_sig;
mod type_generics;
mod type_generics_calls;
mod type_generics_const_calls;
mod type_generics_infer;
mod type_generics_patterns;
mod type_generics_refs;
mod type_generics_scope;
mod type_generics_subst;
mod visibility;
mod visibility_check;
mod visibility_isolate;
