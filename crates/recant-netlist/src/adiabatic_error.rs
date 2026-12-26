#![doc = "Typed error diagnostics for adiabatic lowering, phase-timing verification, and dual-rail simulation."]

use std::error::Error;
use std::fmt;

use crate::adiabatic::{AdiabaticCellKind, CellId, ClockPhase, RailId, WireId};

#[doc = "Typed error returned by adiabatic lowering, phase-timing verification, or dual-rail simulation."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdiabaticError {
    #[doc = "Word width is outside `1..=32`."]
    InvalidWidth {
        #[doc = "Invalid requested width."]
        width: usize,
    },
    #[doc = "Zero-ancilla variable index is out of range."]
    ZeroVarOutOfRange {
        #[doc = "Invalid variable index."]
        index: usize,
        #[doc = "Number of declared store variables."]
        var_count: usize,
    },
    #[doc = "Duplicate zero-ancilla variable index."]
    DuplicateZeroVar {
        #[doc = "Duplicated variable index."]
        index: usize,
    },
    #[doc = "Fail-closed rejection of irreversible or unsupported R-MIR flag/memory operation."]
    UnsupportedFlag {
        #[doc = "Rejected operation label (`burn`, `unburn`, `park`, `wake`, `io_flag`, `mem`)."]
        op: &'static str,
    },
    #[doc = "Netlist exceeded a fail-closed stage, cell, or wire cap."]
    LimitExceeded {
        #[doc = "Resource name (`stages`, `cells`, or `wires`)."]
        kind: &'static str,
        #[doc = "Observed count."]
        count: usize,
        #[doc = "Configured fail-closed limit."]
        limit: usize,
    },
    #[doc = "Upstream reversible lowering or R-MIR check failed."]
    LoweringFailed {
        #[doc = "Underlying error diagnostic."]
        message: String,
    },
    #[doc = "Netlist contains zero pipeline stages."]
    EmptyNetlist,
    #[doc = "Stage index does not match its position in `stages`."]
    StageIndexMismatch {
        #[doc = "Expected stage index."]
        expected: usize,
        #[doc = "Recorded stage index."]
        found: usize,
    },
    #[doc = "Stage clock phase does not match `ClockPhase::from_stage(stage)`."]
    StagePhaseMismatch {
        #[doc = "Stage index."]
        stage: usize,
        #[doc = "Expected 4-phase clock."]
        expected: ClockPhase,
        #[doc = "Recorded 4-phase clock."]
        found: ClockPhase,
    },
    #[doc = "Stage 0 (input layer) illegally contains active cells."]
    StageZeroHasCells {
        #[doc = "Number of cells found at stage 0."]
        count: usize,
    },
    #[doc = "Duplicate cell identifier encountered."]
    DuplicateCellId {
        #[doc = "Duplicated cell identifier."]
        cell: CellId,
    },
    #[doc = "Cell stage tag does not match its containing stage."]
    CellStageMismatch {
        #[doc = "Cell identifier."]
        cell: CellId,
        #[doc = "Containing stage index."]
        stage: usize,
        #[doc = "Recorded cell stage."]
        found_stage: usize,
    },
    #[doc = "Cell clock phase does not match its containing stage phase."]
    CellPhaseMismatch {
        #[doc = "Cell identifier."]
        cell: CellId,
        #[doc = "Expected clock phase."]
        expected: ClockPhase,
        #[doc = "Recorded clock phase."]
        found: ClockPhase,
    },
    #[doc = "Cell input or output arity does not match its `AdiabaticCellKind`."]
    CellArityMismatch {
        #[doc = "Cell identifier."]
        cell: CellId,
        #[doc = "Cell kind."]
        kind: AdiabaticCellKind,
        #[doc = "True when checking output arity, false for input arity."]
        is_output: bool,
        #[doc = "Expected arity."]
        expected: usize,
        #[doc = "Actual arity."]
        found: usize,
    },
    #[doc = "Cell violates strict 4-phase adjacency (`input.stage + 1 == cell.stage`, `output.stage == cell.stage`)."]
    PhaseAdjacencyViolation {
        #[doc = "Offending cell identifier."]
        cell: CellId,
        #[doc = "Cell stage index."]
        cell_stage: usize,
        #[doc = "Offending wire identifier."]
        wire: WireId,
        #[doc = "Offending wire stage index."]
        wire_stage: usize,
    },
    #[doc = "Wire reference is out of range."]
    WireOutOfRange {
        #[doc = "Referenced wire identifier."]
        wire: WireId,
        #[doc = "Total wires in the netlist."]
        wire_count: usize,
    },
    #[doc = "Wire `id` field does not match its index in `wires`."]
    WireIdMismatch {
        #[doc = "Expected wire identifier."]
        expected: WireId,
        #[doc = "Recorded wire identifier."]
        found: WireId,
    },
    #[doc = "Wire clock phase does not match `ClockPhase::from_stage(stage)` or stage bounds."]
    WirePhaseMismatch {
        #[doc = "Wire identifier."]
        wire: WireId,
        #[doc = "Recorded wire stage."]
        stage: usize,
        #[doc = "Expected clock phase."]
        expected: ClockPhase,
        #[doc = "Recorded clock phase."]
        found: ClockPhase,
    },
    #[doc = "Dual-rail wire shorts its true rail `q` to its complement rail `qb`."]
    RailShort {
        #[doc = "Offending wire identifier."]
        wire: WireId,
        #[doc = "Shorted physical rail identifier."]
        rail: RailId,
    },
    #[doc = "Physical rail identifier is reused across two wires."]
    DuplicateRail {
        #[doc = "Colliding physical rail identifier."]
        rail: RailId,
        #[doc = "First owning wire."]
        first_wire: WireId,
        #[doc = "Second owning wire."]
        second_wire: WireId,
    },
    #[doc = "Multiple cells drive the same dual-rail wire."]
    DuplicateDriver {
        #[doc = "Multiply driven wire identifier."]
        wire: WireId,
    },
    #[doc = "Wire has no valid stage-0 source or active cell driver."]
    UndrivenWire {
        #[doc = "Undriven wire identifier."]
        wire: WireId,
        #[doc = "Wire stage index."]
        stage: usize,
    },
    #[doc = "Primary, scratch, or constant input wire is not located at stage 0."]
    InputStageMismatch {
        #[doc = "Offending input wire."]
        wire: WireId,
        #[doc = "Observed wire stage."]
        stage: usize,
    },
    #[doc = "Output wire is not located at the terminal stage or is unreachable from stage 0."]
    OutputNotAtTerminalStage {
        #[doc = "Offending output wire."]
        wire: WireId,
        #[doc = "Observed wire stage."]
        stage: usize,
        #[doc = "Terminal stage index."]
        terminal: usize,
    },
    #[doc = "Port list reuses a wire identifier."]
    DuplicatePortWire {
        #[doc = "Port list label (`input`, `scratch_input`, `const`, `output`, `scratch_output`)."]
        port_kind: &'static str,
        #[doc = "Duplicated wire identifier."]
        wire: WireId,
    },
    #[doc = "Recorded metric disagrees with the recomputed cell/wire totals."]
    MetricsMismatch {
        #[doc = "Name of the mismatched metric field."]
        field: &'static str,
        #[doc = "Recomputed expected value."]
        expected: u64,
        #[doc = "Recorded value in `AdiabaticNetlist::metrics`."]
        found: u64,
    },
    #[doc = "Input or output vector length does not match netlist ports."]
    InputLengthMismatch {
        #[doc = "Expected vector length."]
        expected: usize,
        #[doc = "Provided vector length."]
        found: usize,
    },
    #[doc = "Store word value exceeds the netlist bit width."]
    WordExceedsWidth {
        #[doc = "Variable name."]
        var: String,
        #[doc = "Out-of-range word value."]
        value: u32,
        #[doc = "Netlist word width."]
        width: usize,
    },
    #[doc = "Zero-constrained ancilla or scratch wire is non-zero."]
    NonZeroAncillaInput {
        #[doc = "Ancilla wire identifier."]
        wire: WireId,
    },
    #[doc = "Dual-rail complement invariant `q == !qb` was violated during simulation."]
    DualRailViolation {
        #[doc = "Wire identifier."]
        wire: WireId,
        #[doc = "True rail logic level."]
        q: bool,
        #[doc = "Complement rail logic level."]
        qb: bool,
    },
    #[doc = "Internal scratch output wire did not uncompute to 0 on a zero-garbage circuit."]
    GarbageOnScratchOutput {
        #[doc = "Scratch output wire identifier."]
        wire: WireId,
    },
    #[doc = "Backward simulation requires a `zero_garbage` reversible adiabatic netlist."]
    NonReversibleNetlist,
    #[doc = "Backward simulation encountered an inconsistent wire assignment."]
    BackwardContradiction {
        #[doc = "Conflicting wire identifier."]
        wire: WireId,
    },
    #[doc = "Backward simulation could not uniquely determine an input wire."]
    BackwardUnderdetermined {
        #[doc = "Undetermined wire identifier."]
        wire: WireId,
    },
    #[doc = "Forward or backward simulation disagreed with reference `Netlist` or R-MIR execution."]
    ParityMismatch {
        #[doc = "Diagnostic describing the mismatch."]
        message: String,
    },
}

impl fmt::Display for AdiabaticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWidth { width } => write!(f, "width {width} is out of range 1..=32"),
            Self::ZeroVarOutOfRange { index, var_count } => {
                write!(
                    f,
                    "zero variable index {index} out of range (0..{var_count})"
                )
            }
            Self::DuplicateZeroVar { index } => write!(f, "duplicate zero variable index {index}"),
            Self::UnsupportedFlag { op } => {
                write!(f, "adiabatic lowering refuses unsupported `{op}` operation")
            }
            Self::LimitExceeded { kind, count, limit } => {
                write!(
                    f,
                    "adiabatic netlist {kind} count {count} exceeds limit {limit}"
                )
            }
            Self::LoweringFailed { message } => write!(f, "adiabatic lowering failed: {message}"),
            Self::EmptyNetlist => write!(f, "adiabatic netlist has no stages"),
            Self::StageIndexMismatch { expected, found } => {
                write!(
                    f,
                    "stage index mismatch: expected {expected}, found {found}"
                )
            }
            Self::StagePhaseMismatch {
                stage,
                expected,
                found,
            } => write!(
                f,
                "stage {stage} phase mismatch: expected {}, found {}",
                expected.as_str(),
                found.as_str()
            ),
            Self::StageZeroHasCells { count } => {
                write!(f, "stage 0 must contain only inputs, found {count} cells")
            }
            Self::DuplicateCellId { cell } => write!(f, "duplicate cell id {}", cell.0),
            Self::CellStageMismatch {
                cell,
                stage,
                found_stage,
            } => write!(
                f,
                "cell {} in stage {stage} reports stage {found_stage}",
                cell.0
            ),
            Self::CellPhaseMismatch {
                cell,
                expected,
                found,
            } => write!(
                f,
                "cell {} phase mismatch: expected {}, found {}",
                cell.0,
                expected.as_str(),
                found.as_str()
            ),
            Self::CellArityMismatch {
                cell,
                kind,
                is_output,
                expected,
                found,
            } => write!(
                f,
                "cell {} ({kind:?}) {} arity mismatch: expected {expected}, found {found}",
                cell.0,
                if *is_output { "output" } else { "input" }
            ),
            Self::PhaseAdjacencyViolation {
                cell,
                cell_stage,
                wire,
                wire_stage,
            } => write!(
                f,
                "phase adjacency violation at cell {} (stage {cell_stage}): wire {} is at stage {wire_stage}",
                cell.0, wire.0
            ),
            Self::WireOutOfRange { wire, wire_count } => {
                write!(f, "wire {} out of range (0..{wire_count})", wire.0)
            }
            Self::WireIdMismatch { expected, found } => {
                write!(
                    f,
                    "wire id mismatch: expected {}, found {}",
                    expected.0, found.0
                )
            }
            Self::WirePhaseMismatch {
                wire,
                stage,
                expected,
                found,
            } => write!(
                f,
                "wire {} (stage {stage}) phase mismatch: expected {}, found {}",
                wire.0,
                expected.as_str(),
                found.as_str()
            ),
            Self::RailShort { wire, rail } => {
                write!(
                    f,
                    "rail short on wire {}: q and qb both reference rail {}",
                    wire.0, rail.0
                )
            }
            Self::DuplicateRail {
                rail,
                first_wire,
                second_wire,
            } => write!(
                f,
                "duplicate rail {} shared by wire {} and wire {}",
                rail.0, first_wire.0, second_wire.0
            ),
            Self::DuplicateDriver { wire } => write!(f, "duplicate driver on wire {}", wire.0),
            Self::UndrivenWire { wire, stage } => {
                write!(f, "wire {} at stage {stage} has no driver", wire.0)
            }
            Self::InputStageMismatch { wire, stage } => {
                write!(
                    f,
                    "input wire {} must be at stage 0, found stage {stage}",
                    wire.0
                )
            }
            Self::OutputNotAtTerminalStage {
                wire,
                stage,
                terminal,
            } => write!(
                f,
                "output wire {} at stage {stage} is not reachable at terminal stage {terminal}",
                wire.0
            ),
            Self::DuplicatePortWire { port_kind, wire } => {
                write!(f, "duplicate {port_kind} port wire {}", wire.0)
            }
            Self::MetricsMismatch {
                field,
                expected,
                found,
            } => write!(
                f,
                "metrics mismatch on `{field}`: expected {expected}, found {found}"
            ),
            Self::InputLengthMismatch { expected, found } => {
                write!(
                    f,
                    "vector length mismatch: expected {expected}, found {found}"
                )
            }
            Self::WordExceedsWidth { var, value, width } => {
                write!(f, "variable `{var}` value {value:#x} exceeds {width} bits")
            }
            Self::NonZeroAncillaInput { wire } => {
                write!(f, "ancilla wire {} must be 0", wire.0)
            }
            Self::DualRailViolation { wire, q, qb } => {
                write!(f, "dual-rail violation on wire {}: q={q}, qb={qb}", wire.0)
            }
            Self::GarbageOnScratchOutput { wire } => {
                write!(f, "non-zero garbage on scratch output wire {}", wire.0)
            }
            Self::NonReversibleNetlist => {
                write!(f, "cannot evaluate backward on a non-zero-garbage netlist")
            }
            Self::BackwardContradiction { wire } => {
                write!(f, "backward simulation contradiction on wire {}", wire.0)
            }
            Self::BackwardUnderdetermined { wire } => {
                write!(f, "backward simulation could not determine wire {}", wire.0)
            }
            Self::ParityMismatch { message } => write!(f, "parity mismatch: {message}"),
        }
    }
}

impl Error for AdiabaticError {}
