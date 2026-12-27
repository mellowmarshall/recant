//! Definition laws for a Bend 2 specification (the generation contract of
//! PLAYBOOK §4).
//!
//! A definition law restates one `def` of a specification, one equation per
//! case of its `match` tree. Each equation is proven by evaluation (`{==}`),
//! so a stale law fails the check; regenerating after a change to the
//! specification makes it pass again. So the laws are a reviewed record of
//! what every definition does: a change to the specification shows up as a
//! diff of the generated laws, which a reviewer reads. The generator stops
//! with an error on syntax it does not handle.
//!
//! The parser handles the subset of Bend the specifications use: `type ...
//! is Data` declarations, and `def` bodies that are an expression or a tree
//! of `match` statements over parameters and pattern fields, with
//! constructor, `0n`/`1n+p` and `WCon`/`WNil` patterns.

pub mod kernels;
mod laws;
pub mod pipeline;
pub mod pipeline_equiv_laws;
pub mod smt_laws;
mod smt_laws_hazards;
pub mod spatial_l13_laws;
pub mod spatial_l13_lower;
pub mod spatial_l13_opt;
mod text;

pub use laws::{Generated, generate};
