//! Failure context for lowering, structural verification, and execution.

use super::OpticalEligibility;
use crate::adiabatic::{AdiabaticError, AdiabaticFamily};
use recant_mir::ir::Dir;
use std::fmt;

/// Execution model or lowering step responsible for a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// R-MIR interpreter.
    Reference,
    /// Scheduled gate graph underlying structural Verilog.
    Verilog,
    /// Reversible primitive sequence.
    Gates,
    /// Four-phase CMOS pipeline.
    Adiabatic(AdiabaticFamily),
    /// Clements dual-rail mesh.
    Optical,
}

/// First failure in deterministic target and vector order.
/// Bit vectors are packed into words in declaration order, bit zero first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EquivMismatch {
    /// A target could not be built.
    Lowering {
        /// Failing backend.
        target: Target,
        /// Diagnostic from that backend.
        reason: String,
    },
    /// A module containing absorption cannot be inverted by any target.
    NonReversible {
        /// Optical exclusion for the same module.
        optical: OpticalEligibility<()>,
    },
    /// An invalid stage, phase, connection, or resource total, before simulation.
    Timing {
        /// Pipeline under verification.
        family: AdiabaticFamily,
        /// Exact stage, cell, or wire diagnostic.
        violation: AdiabaticError,
    },
    /// A simulation failed before returning a complete bit vector.
    Simulation {
        /// Failing backend.
        target: Target,
        /// Initial store for replay.
        input: Vec<u32>,
        /// Diagnostic from that backend.
        reason: String,
    },
    /// A forward result differs from the reference, or an inverse lost input bits.
    Bits {
        /// Failing backend.
        target: Target,
        /// Forward parity or backward recovery.
        direction: Dir,
        /// Initial store for replay.
        input: Vec<u32>,
        /// Reference output or original input.
        expected: Vec<u32>,
        /// Actual output of this target.
        observed: Vec<u32>,
    },
}

impl fmt::Display for EquivMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lowering { target, reason } => write!(f, "{target:?} lowering failed: {reason}"),
            Self::NonReversible { optical } => write!(f, "irreversible module: {optical:?}"),
            Self::Timing { family, violation } => {
                write!(f, "{} timing: {violation}", family.as_str())
            }
            Self::Simulation {
                target,
                input,
                reason,
            } => write!(f, "{target:?} on {input:?}: {reason}"),
            Self::Bits {
                target,
                direction,
                input,
                expected,
                observed,
            } => write!(
                f,
                "{target:?} {direction:?} on {input:?}: expected {expected:?}, observed {observed:?}"
            ),
        }
    }
}

impl std::error::Error for EquivMismatch {}
