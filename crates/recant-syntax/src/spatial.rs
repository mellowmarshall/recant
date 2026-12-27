#![doc = "Edition 2028 region ownership, typed channels and Law L13."]

use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::{Kind, Token};
use crate::read::Reader;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub use crate::types::ScalarType;

/// Execution target of a region.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Architecture {
    /// PISA-T, the default target.
    #[default]
    Pisa,
    /// Two-level adiabatic logic.
    TwoLal,
    /// Split-level two-level adiabatic logic.
    S2Lal,
    /// Resonant traveling wave oscillator.
    Rtwo,
    /// Optical target.
    Optical,
    /// Native target.
    Native,
}

/// Physical transport of a logical FIFO.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Link {
    /// Direct wire.
    #[default]
    Wire,
    /// Hybrid bonding.
    HybridBond,
    /// Serial link.
    Serdes,
    /// Wavelength division multiplexing.
    Wdm,
}

/// Region declarations in source order, before name qualification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Region {
    /// Declared region name.
    pub name: String,
    /// Selected architecture.
    pub arch: Architecture,
    /// Variables and arrays owned by this region.
    pub state: Vec<String>,
    /// Procedures executed in this region.
    pub procedures: Vec<String>,
    /// Declaration extent.
    pub span: Span,
}

/// A channel operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    /// Move from a place to the tail.
    Send,
    /// Move the head into a zero place.
    Recv,
    /// Consume the head at an output horizon.
    Commit,
}

/// A syntactic operation site, recorded once even inside a loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Site {
    /// Declaring procedure within the endpoint region.
    pub procedure: String,
    /// Kind of transfer.
    pub operation: Operation,
    /// Source spelling of the transferred place, absent for commit.
    pub place: Option<String>,
    /// Statement extent.
    pub span: Span,
}

/// One typed single-producer, single-consumer stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Channel {
    /// Declared channel name.
    pub name: String,
    /// Element type before lowering to words.
    pub element: ScalarType,
    /// Capacity in elements.
    pub capacity: u32,
    /// Producer region.
    pub src: String,
    /// Consumer region.
    pub dst: String,
    /// Selected transport.
    pub link: Link,
    /// Transfer sites in source order.
    pub sites: Vec<Site>,
    /// Declaration extent.
    pub span: Span,
}

/// A deterministic view of the spatial declarations of a module.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SpatialGraph {
    /// Islands in declaration order.
    pub regions: Vec<Region>,
    /// FIFO edges in declaration order.
    pub channels: Vec<Channel>,
}

/// Extract and check a self-contained spatial program.
pub fn parse(src: &str) -> Result<SpatialGraph, Vec<Diagnostic>> {
    crate::parse::with_concrete(src, |mut tokens, mut tree| {
        if !crate::edition::is_spatial(&tokens) {
            return Err(vec![Diagnostic::new(
                Code::SpatialEditionRequired,
                tokens.first().map_or(Span::default(), |t| t.span),
                "expected edition \"2028\"",
            )]);
        }
        let graph = prepare(&mut tree, &mut tokens).map_err(|d| vec![d])?;
        let program = Reader::new(&tokens).program(&tree, None, &graph)?;
        recant_ast::check::check(&program)?;
        Ok(graph)
    })?
}

/// Diagnose unmistakable spatial forms only after ordinary parsing failed.
pub(crate) fn edition_error(src: &str, tokens: &[Token]) -> Option<Diagnostic> {
    let same_line = |a: &Token, b: &Token| {
        src.get(a.span.end..b.span.start)
            .is_some_and(|gap| !gap.contains(['\r', '\n']))
    };
    for (i, token) in tokens.iter().enumerate() {
        let [name, rest @ ..] = &tokens[i + 1..] else {
            break;
        };
        if name.kind != Kind::Identifier {
            continue;
        }
        let next = rest.first().map(|t| t.text.as_str());
        let spatial = match token.text.as_str() {
            "region" => matches!(next, Some("at" | "{")),
            "channel" => next == Some(":") && rest.get(1).is_some_and(|t| t.text == "Stream"),
            "send" | "recv" => next == Some(","),
            "commit" => {
                same_line(token, name)
                    && (i == 0
                        || !same_line(&tokens[i - 1], token)
                        || matches!(
                            tokens[i - 1].text.as_str(),
                            "{" | ";" | "then" | "else" | "do" | "loop"
                        ))
            }
            _ => false,
        };
        if spatial {
            return Some(Diagnostic::new(
                Code::SpatialEditionRequired,
                token.span,
                format!("`{}` requires edition \"2028\"", token.text),
            ));
        }
    }
    None
}

/// A malformed capacity or target is a bad spatial descriptor even when
/// its magnitude cannot be represented by the literal token class.
pub(crate) fn lexical_errors(
    tokens: &[Token],
    tree: &Cst,
    mut errors: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    if crate::edition::is_spatial(tokens) {
        let r = Reader::new(tokens);
        let descriptors = tree
            .kids
            .iter()
            .flat_map(|item| &item.kids)
            .filter(|item| matches!(item.rule, Rule::ChannelDeclaration | Rule::RegionDefinition))
            .flat_map(|item| {
                item.kids.iter().filter(|c| {
                    matches!(
                        c.rule,
                        Rule::Architecture | Rule::ConstWord | Rule::Identifier
                    )
                })
            })
            .map(|node| r.span(node))
            .collect::<Vec<_>>();
        for d in &mut errors {
            if d.code == Code::BadLiteral
                && descriptors
                    .iter()
                    .any(|s| s.start <= d.span.start && d.span.end <= s.end)
            {
                d.code = Code::InvalidChannelSpec;
            }
        }
    }
    recant_ast::diag::bound(errors, false)
}

pub(crate) fn prepare(tree: &mut Cst, tokens: &mut [Token]) -> Result<SpatialGraph, Diagnostic> {
    if !tokens
        .iter()
        .any(|t| t.kind == Kind::Terminal && crate::edition::spatial_only(&t.text))
    {
        return Ok(SpatialGraph::default());
    }
    let reader = Reader::new(tokens);
    let layout = crate::spatial_parse::constants(tree, &reader)?;
    let mut graph = crate::spatial_parse::declarations(tree, &reader, &layout)?;
    crate::spatial_check::resolve(tree, tokens, &mut graph)?;
    Ok(graph)
}

impl SpatialGraph {
    pub(crate) fn lower(&self, tree: &mut Cst, tokens: &mut Vec<Token>) -> Result<(), Diagnostic> {
        if self.regions.is_empty() {
            return Ok(());
        }
        let layout = crate::spatial_parse::constants(tree, &Reader::new(tokens))?;
        let commits = crate::spatial_schedule::check(tree, tokens, &layout, self)?;
        let header = tree
            .kids
            .iter_mut()
            .find(|n| n.rule == Rule::ModuleHeader)
            .expect("program module header");
        crate::spatial_lower::storage(header, tokens, self, &commits)
    }
}
