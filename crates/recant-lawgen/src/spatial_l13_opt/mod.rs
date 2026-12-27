#![doc = "Edition 2028 L13-Opt. Finite SPSC batches with empty boundary queues."]
#![doc = "A law relates successful source executions to their rewrites. Relay registers"]
#![doc = "start and finish clean. Commit receipts are observable and forbid inversion."]
#![doc = "Run the spatial_l13_opt_report example with an output directory for evidence."]

mod bend;
mod catalog;
mod model;
mod oracle;
mod report;
mod rewrites;
mod schedule;
mod smt;

pub use bend::generate_spatial_l13_opt_bend_laws;
pub use model::{
    Channel, MAX_CAPACITY, MAX_CHANNELS, MAX_OPS, MAX_REGIONS, Op, Program, REGISTERS, State,
};
pub use oracle::{Execution, execute, run_oracle};
pub use report::{Report, verify_spatial_l13_opt};
pub use rewrites::{BrokenRewrite, Comparison, Rewrite};
pub use schedule::Policy;
pub use smt::{Obligation, generate_spatial_l13_opt, prove};

use std::fmt;

#[doc = "Failures are never counted as proofs or as counterexamples."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OptLawError {
    #[doc = "The indicated resource exceeds the finite domain."]
    Bound(&'static str),
    #[doc = "Malformed topology, operation or input state."]
    Invalid(&'static str),
    #[doc = "The rewrite precondition does not hold."]
    Refused(&'static str),
    #[doc = "No remaining head operation has a token or enough credits."]
    Deadlock,
    #[doc = "A pop would destroy a live register (region, register)."]
    Dirty(usize, usize),
    #[doc = "A committed execution cannot be reversed."]
    Horizon,
    #[doc = "A checked relation or a counterexample replay failed."]
    Mismatch(&'static str),
    #[doc = "The solver failed or returned unexpected evidence."]
    Solver(String),
}

impl fmt::Display for OptLawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "L13-Opt {self:?}")
    }
}

impl std::error::Error for OptLawError {}

type Result<T> = std::result::Result<T, OptLawError>;

#[doc = "The three bounded spatial rewrite laws."]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum LawId {
    #[doc = "Transfer two consecutive words as one issue."]
    Coalesce,
    #[doc = "Eliminate a clean forwarding region."]
    ContractRelay,
    #[doc = "Exchange two independent local operations."]
    RetimeSwap,
}

impl LawId {
    #[doc = "Complete law catalog in report order."]
    pub const ALL: [Self; 3] = [Self::Coalesce, Self::ContractRelay, Self::RetimeSwap];
}
