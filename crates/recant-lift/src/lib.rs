#![doc = include_str!("../README.md")]

pub mod cfg;
pub mod embed;
pub mod error;
pub mod inplace;
pub mod llvm;
pub mod ops;
pub mod parse;
pub mod relation;
pub mod walk;

pub use embed::{FUEL, Lifted, Stats, lift};
pub use error::Error;
