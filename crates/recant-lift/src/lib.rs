#![doc = include_str!("../README.md")]

pub mod bound;
pub mod cfg;
pub mod consume;
pub mod divide;
pub mod embed;
pub mod error;
pub mod inplace;
pub mod llvm;
pub mod low64;
pub mod memory;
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
pub mod trips;
pub mod unroll;
pub mod walk;
pub mod wrap;

pub use bound::Steps;
pub use consume::Contract;
pub use embed::{FUEL, Lifted, Stats, lift, lift_copy, lift_copy_with, lift_with};
pub use error::Error;
pub use slice::Slice;
pub use unroll::Unrolled;
