//! Lower the checked Edition 2028 AST and its spatial declarations to Law L13.
//!
//! A bare `recant_ast::ast::Program` erases edition, channel sites and hardware.
//! Use the two checked views of **the same source**. The adapter expands in the
//! caller so that MIR and its backends remain independent of the parser.
//!
//! ```
//! use recant_mir::{spatial_ast::lower_program, spatial_declarations};
//! use recant_mir::spatial::{SchedulePolicy, exec_forward};
//! let src = include_str!("../../../../spec/lang/ed2028/pipeline_2stage.rc");
//! let ast = recant_syntax::contracts::parse(src).unwrap();
//! let graph = recant_syntax::spatial::parse(src).unwrap();
//! let lowered = lower_program(&ast.program, &spatial_declarations!(ast, graph)).unwrap();
//! let flat = [17, 42, 0, 0, 3, 3, 0, 0, 0, 0, 0];
//! let initial = lowered.initial_state(&flat).unwrap();
//! let run = exec_forward(&lowered.program, &initial, SchedulePolicy::ClockDriven).unwrap();
//! assert_eq!(lowered.final_store(&flat, &run).unwrap()[2..4], [17, 42]);
//! ```
//!
//! The finite subset supports scalar state, region calls (including local
//! helpers), swaps, scalar transfers, addition, subtraction and XOR by a
//! literal or register, and rotation by a literal. Register addition and
//! subtraction each expand to 675 reversible steps with three scratch words.
//! Expansion is bounded to 2^20 AST visits and local instructions combined.
//! The existing FIFO width guard applies to the entire MIR
//! word. Narrow values must have zero high bits, including signed payloads.
//! Wide pairs, indexed transfers, dynamic control flow and unknown forms fail
//! closed. Region-local scratch is zero at both boundaries.

mod arithmetic;
mod declarations;
mod layout;
mod lower;
mod ops;
mod transfer;

pub use declarations::{Channel, Declarations, Region, Site, Transfer};
pub use layout::{RingLayout, StateSlot};
pub use lower::lower_program;

use crate::spatial::{ChannelId, RegionId, SpatialError, SpatialProgram};
use recant_ast::{diag::Diagnostic, span::Span};
use std::collections::BTreeMap;

/// The network and its correspondence to the checked source and flat store.
/// IDs follow declaration order. Register positions follow state order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredSpatialProgram {
    /// One checked Kahn trace per region.
    pub program: SpatialProgram,
    /// Region name to stable ID.
    pub region_names: BTreeMap<String, RegionId>,
    /// Stream name to stable ID.
    pub channel_names: BTreeMap<String, ChannelId>,
    /// (Region name, unqualified state name) to both storage locations.
    pub state_layout: BTreeMap<(String, String), StateSlot>,
    /// Ring metadata and absolute offsets into the flat store.
    pub channel_layout: BTreeMap<ChannelId, RingLayout>,
    /// Flat store length, including memory and transfer temporaries.
    pub flat_words: usize,
    /// Direct calls in main, independent of the Kahn issue order.
    pub call_order: Vec<String>,
    /// Interleave per-channel output logs in source order for R-MIR.
    pub commit_order: Vec<ChannelId>,
    temporaries: std::ops::Range<usize>,
}

/// A source, layout, or Law L13 failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpatialAstError {
    /// An explicit 2028 header is required.
    EditionRequired,
    /// Both regions and streams must be declared.
    MissingDeclarations,
    /// The core checker rejected a name, alias or call.
    InvalidAst(Vec<Diagnostic>),
    /// A spatial name is repeated.
    Duplicate(String),
    /// Unknown endpoint or owner.
    UnknownRegion(String),
    /// The scalar requires multiple words or has no supported representation.
    UnsupportedType(String),
    /// The stream needs a positive, addressable capacity.
    InvalidCapacity(String),
    /// The requested target is unknown.
    UnknownTarget(String),
    /// An unsupported statement, call or expression.
    Unsupported(Span),
    /// The core AST and declaration views disagree.
    Layout(String),
    /// The source-order schedule cannot run from empty FIFOs.
    Schedule(ChannelId),
    /// The call graph is recursive or too large for a finite trace.
    ExpansionLimit,
    /// Bad flat store shape, FIFO metadata or nonzero scratch.
    InvalidStore,
    /// The spatial validator or executor refused the network.
    Spatial(SpatialError),
}

impl From<SpatialError> for SpatialAstError {
    fn from(value: SpatialError) -> Self {
        Self::Spatial(value)
    }
}

impl std::fmt::Display for SpatialAstError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Edition 2028 spatial lowering: {self:?}")
    }
}

impl std::error::Error for SpatialAstError {}
