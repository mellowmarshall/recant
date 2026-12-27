//! Edition 2027 effect names shared by completion and code actions.

use crate::imports::Source;
use crate::symbols::Tokens;
use crate::syntax_nodes::enclosing;
use recant_syntax::engine::run;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clause {
    Needs,
    Fails,
}

impl Clause {
    pub(crate) fn keyword(self) -> &'static str {
        match self {
            Self::Needs => "needs",
            Self::Fails => "fails",
        }
    }

    pub(crate) fn entries(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Needs => &[
                ("Burn", "Erase a public word with `burn`."),
                ("Horizon", "Access the input or output stream."),
                (
                    "Memory",
                    "Access data memory, arrays, or memory-backed call frames.",
                ),
                ("Park", "Park or wake a word to change its charge state."),
            ],
            Self::Fails => &[
                (
                    "Bounds",
                    "A memory, array, or slice access can go out of bounds.",
                ),
                ("DivZero", "An integer divisor can be zero."),
                (
                    "Assert",
                    "An assertion or a reversible control-flow check can fail.",
                ),
                (
                    "Horizon",
                    "Input exchange or reversing an irreversible operation can trap.",
                ),
                ("Frame", "A recursive call can exhaust its frame space."),
            ],
        }
    }

    /// Locate a list slot even while the user is still typing the closing delimiter.
    pub(crate) fn slot(source: &Source, at: usize) -> Option<(Self, usize)> {
        let tokens = &source.tokens;
        let mut open = at.checked_sub(1)?;
        while tokens[open].text == "," {
            if tokens[open.checked_sub(1)?].kind != Kind::Identifier {
                return None;
            }
            open = open.checked_sub(2)?;
        }
        let spatial_paren = tokens[open].text == "(" && recant_syntax::edition::is_spatial(tokens);
        if tokens[open].text != "[" && !spatial_paren {
            return None;
        }
        let keyword = open.checked_sub(1)?;
        let clause = match tokens[keyword].text.as_str() {
            "needs" => Self::Needs,
            "fails" if !spatial_paren => Self::Fails,
            _ => return None,
        };
        let previous = tokens.get(keyword.checked_sub(1)?)?;
        let head = enclosing(
            source,
            previous.span,
            &[
                Rule::ParameterList,
                Rule::EffectClause,
                Rule::ContractClause,
            ],
        );
        if head.is_none_or(|node| node.end != keyword) {
            let before = &tokens[..keyword];
            let start = before
                .iter()
                .rposition(|t| matches!(t.text.as_str(), "fn" | "law" | "proof" | "{" | "}"))?;
            if !matches!(before[start].text.as_str(), "law" | "proof") {
                return None;
            }
            crate::analysis::deep(|| law_or_proof_header(&before[start..]))?;
        }
        Some((clause, open))
    }
}

fn law_or_proof_header(tokens: &[Token]) -> Option<()> {
    let input = Tokens(tokens);
    let mut at = run(&input, Rule::Identifier, 1).ok()?.end;
    if tokens[0].text == "proof" {
        if tokens.get(at)?.text != "for" {
            return None;
        }
        at = run(&input, Rule::QualifiedName, at + 1).ok()?.end;
    }
    if tokens.get(at)?.text == "<" {
        at = run(&input, Rule::ConstParameters, at).ok()?.end;
    }
    at = run(&input, Rule::ModernParameterList, at).ok()?.end;
    while let Some(token) = tokens.get(at) {
        let rule = match token.text.as_str() {
            "needs" | "fails" => Rule::EffectClause,
            "requires" | "ensures" => Rule::ContractClause,
            _ => return None,
        };
        at = run(&input, rule, at).ok()?.end;
    }
    Some(())
}
