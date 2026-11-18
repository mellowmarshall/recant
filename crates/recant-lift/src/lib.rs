#![doc = include_str!("../README.md")]

pub mod bound;
pub mod cfg;
pub mod consume;
pub mod divide;
pub mod embed;
pub mod error;
pub(crate) mod gate;
pub(crate) mod gate_construct;
pub(crate) mod gate_decl;
pub(crate) mod gate_define;
pub(crate) mod gate_flow;
pub(crate) mod gate_int;
pub(crate) mod gate_mem;
pub(crate) mod gate_meta;
pub(crate) mod gate_meta_di;
pub(crate) mod gate_module;
pub(crate) mod gate_names;
pub(crate) mod gate_phi;
pub(crate) mod gate_text;
pub(crate) mod gate_touched;
pub(crate) mod gate_words;
pub(crate) mod index_phi;
pub mod index_zext;
pub mod inplace;
pub(crate) mod lex;
pub(crate) mod lex_line;
pub(crate) mod line;
pub mod llvm;
pub(crate) mod local;
pub mod low64;
pub mod memory;
mod memory_index;
mod memory_layout;
pub mod ops;
pub mod panic;
pub mod parse;
pub mod parse_inst;
pub mod parse_ret;
pub mod position;
pub mod relation;
pub mod rmw;
pub mod rules;
pub mod slice;
pub(crate) mod slice_ptr;
pub mod store;
pub mod straight;
pub mod table;
pub mod target;
pub mod trip_fold;
pub mod trips;
pub mod two64;
pub(crate) mod two64_div;
pub(crate) mod two64_groups;
pub mod unroll;
pub mod walk;
pub mod wrap;

pub use bound::Steps;
pub use consume::Contract;
pub use embed::{
    FUEL, Lifted, Stats, lift, lift_copy, lift_copy_gated, lift_copy_with, lift_copy_with_gated,
    lift_gated, lift_with, lift_with_gated,
};
pub use error::Error;
pub use gate_text::{Gated, gate};
pub use slice::Slice;
pub use unroll::Unrolled;
