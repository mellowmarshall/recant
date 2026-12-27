use super::SpatialAstError;
use crate::spatial::LinkKind;
use crate::target::TargetArch;
use recant_ast::span::Span;

/// Borrowed surface declarations erased during core elaboration.
#[derive(Debug)]
pub struct Declarations<'a> {
    /// Declared or default edition of the checked program.
    pub edition: &'a str,
    /// Number of declared registers before compiler temporaries.
    pub declared: usize,
    /// Array offsets in the R-MIR memory segment.
    pub arrays: &'a [recant_ast::contracts::Region],
    /// Regions in declaration order.
    pub regions: Vec<Region<'a>>,
    /// Streams in declaration order.
    pub channels: Vec<Channel<'a>>,
}

/// A single clock domain.
#[derive(Debug)]
pub struct Region<'a> {
    /// Declared name.
    pub name: &'a str,
    /// Surface target spelling, defaulting to pisa.
    pub arch: &'a str,
    /// Declared state in local register order.
    pub state: &'a [String],
}

/// A typed directed stream.
#[derive(Debug)]
pub struct Channel<'a> {
    /// Stream name.
    pub name: &'a str,
    /// Scalar type name.
    pub element: &'a str,
    /// FIFO depth in elements.
    pub capacity: u32,
    /// Producer name.
    pub src: &'a str,
    /// Consumer name.
    pub dst: &'a str,
    /// Transport, defaulting to synchronous wires.
    pub link: LinkKind,
    /// Transfer sites in source order.
    pub sites: Vec<Site<'a>>,
}

/// A checked transfer, before array elaboration.
#[derive(Debug)]
pub struct Site<'a> {
    /// Common source range of the elaborated instructions.
    pub span: Span,
    /// Unqualified endpoint procedure.
    pub procedure: &'a str,
    /// Source operation.
    pub transfer: Transfer,
    /// Local scalar, absent for a commit.
    pub place: Option<&'a str>,
}

/// Operations on a forward stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// Move a register onto the tail.
    Send,
    /// Move the head to a register.
    Recv,
    /// Output the head at a checked horizon.
    Commit,
}

/// Borrow metadata from the same source's checked `Contracted` and
/// `recant_syntax::spatial::SpatialGraph`. Match parser enums exhaustively at
/// the parser boundary, without introducing a normal dependency on syntax.
#[macro_export]
macro_rules! spatial_declarations {
    ($ast:expr, $graph:expr) => {{
        use ::recant_syntax::spatial::{Architecture, Link, Operation};
        use $crate::spatial::LinkKind;
        use $crate::spatial_ast::{Channel, Declarations, Region, Site, Transfer};
        let ast = &$ast;
        let graph = &$graph;
        Declarations {
            edition: ast.edition,
            declared: ast.declared,
            arrays: &ast.arrays,
            regions: graph
                .regions
                .iter()
                .map(|r| Region {
                    name: &r.name,
                    state: &r.state,
                    arch: match r.arch {
                        Architecture::Pisa => "pisa",
                        Architecture::TwoLal => "2lal",
                        Architecture::S2Lal => "s2lal",
                        Architecture::Rtwo => "rtwo",
                        Architecture::Optical => "optical",
                        Architecture::Native => "native",
                    },
                })
                .collect(),
            channels: graph
                .channels
                .iter()
                .map(|c| Channel {
                    name: &c.name,
                    element: c.element.name(),
                    capacity: c.capacity,
                    src: &c.src,
                    dst: &c.dst,
                    link: match c.link {
                        Link::Wire => LinkKind::SyncWire,
                        Link::HybridBond => LinkKind::HybridBond,
                        Link::Serdes => LinkKind::SerDes,
                        Link::Wdm => LinkKind::OpticalWdm,
                    },
                    sites: c
                        .sites
                        .iter()
                        .map(|s| Site {
                            span: s.span,
                            procedure: &s.procedure,
                            place: s.place.as_deref(),
                            transfer: match s.operation {
                                Operation::Send => Transfer::Send,
                                Operation::Recv => Transfer::Recv,
                                Operation::Commit => Transfer::Commit,
                            },
                        })
                        .collect(),
                })
                .collect(),
        }
    }};
}

/// `[I] UNCALIBRATED` scheduling assumptions in ps. The 2LAL, S2LAL and
/// optical values follow recant-engine's default island profiles. RTWO uses
/// the S2LAL family like recant-opt's eight-phase profile, at a separate
/// nominal 100 ps period. PISA and host use a common 1 GHz reference.
pub(super) fn target(arch: &str) -> Result<(TargetArch, u64), SpatialAstError> {
    use TargetArch::*;
    Ok(match arch {
        "pisa" => (PisaT, 1000),
        "2lal" => (Adiabatic2Lal, 200),
        "s2lal" => (Adiabatic2Lal, 300),
        "rtwo" => (Adiabatic2Lal, 100),
        "optical" => (OpticalMzi, 40),
        "native" => (NativeHost, 1000),
        _ => return Err(SpatialAstError::UnknownTarget(arch.into())),
    })
}

pub(super) fn width(element: &str) -> Result<u16, SpatialAstError> {
    Ok(match element {
        "bool" => 1,
        "u8" | "i8" => 8,
        "u16" | "i16" => 16,
        "u32" | "i32" | "q16" => 32,
        _ => return Err(SpatialAstError::UnsupportedType(element.into())),
    })
}
