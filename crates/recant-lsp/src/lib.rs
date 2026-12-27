#![doc = "Recant language services over Language Server Protocol stdio framing."]

mod analysis;
mod analysis_index;
mod borrow_loop_quickfix;
mod cleanup_actions;
mod cleanup_casts;
mod cleanup_patterns;
mod cleanup_v2;
mod const_array_shape;
mod const_ascii_catalog;
mod const_builtins;
mod const_builtins_catalog;
mod const_byte_splits;
mod const_int_catalog;
mod const_let_methods;
mod const_let_operators;
mod const_let_types;
mod const_pattern_shape;
mod const_pow_div_catalog;
mod const_receiver;
mod const_receiver_returns;
mod const_shift_catalog;
mod const_value_types;
mod const_values;
mod doc_comments;
mod document_links;
mod energy;
mod energy_multiarch;
mod features;
mod handlers;
mod imports;
mod json;
mod multiarch_json;
mod multiarch_rpc;
mod rpc;
mod scalar_constructors;
mod symbols;
mod sync;
mod tuple_symbols;
mod utf16;

use std::io::{self, BufRead, Write};

#[doc = "Serve an LSP session until EOF or an exit notification. Return its process exit code."]
pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<u8> {
    rpc::serve(input, output)
}

mod qualified;

mod const_generics;
mod keyword_docs;
mod record_array_symbols;

mod formatting;
mod impl_symbols;
mod implementation;
mod references;
mod rename;
mod semantic_tokens;
mod semantic_tokens_delta;

mod highlight;
mod inlay_hints;
mod quickfix;
mod syntax_nodes;

mod charge_quickfix;
mod const_match_quickfix;
mod const_mut_quickfix;
mod control_charge_quickfix;
mod ed2027_completions;
mod effect_clause;
mod effect_quickfix;
mod match_quickfix;
mod secret_quickfix;
mod struct_quickfix;
mod trait_quickfix;
mod typo_quickfix;

mod const_combinator_types;
mod const_fn_symbols;
mod const_pattern_fields;
mod const_pattern_symbols;

mod const_record_symbols;
mod enum_pattern_symbols;

mod folding;
mod foreign_types;
mod selection_range;
mod signature_help;
mod syntax_ranges;
mod workspace_symbols;

mod symbol_recovery;

mod call_hierarchy;
mod code_lens;
mod type_definition;

mod on_type_format;
mod organize_imports;
mod range_format;
mod runtime_bool;
mod scalar_types;
mod secret_flow;

mod const_type_annotation;
mod extract_proc;
mod if_let_refactor;
mod invert_refactor;
mod let_annotation;
mod shorthand_refactor;
mod statement_selection;

mod law_symbols;
mod linked_editing;
mod pull_diagnostics;
mod rename_files;
mod rename_files_paths;
mod rename_files_rel;
mod spatial_completions;
mod spatial_hover;
mod spatial_inlay;
mod spatial_lens;
mod spatial_model;
mod spatial_nav;
mod spatial_quickfix;
mod spatial_recover;
mod spatial_rename;
mod spatial_rpc;
mod spatial_symbols;
mod trait_symbols;
