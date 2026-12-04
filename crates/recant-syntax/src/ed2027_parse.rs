use crate::diag::{Diagnostic, bound};
use crate::edition::MODERN_EDITION;
use crate::engine::{self, Cst};
use crate::grammar::{HASH, KW_FN, Rule};
use crate::lexer::{Kind, Lexed, Token};
use crate::parse::{Parsed, Tokens, syntax};
use crate::read::too_deep;
use crate::span::Span;

pub(crate) fn parse(
    src: &str,
    lexed: Lexed,
    allow_header_only: bool,
) -> Result<Parsed, Vec<Diagnostic>> {
    let Lexed {
        tokens, mut errors, ..
    } = lexed;
    let stream = Tokens {
        toks: &tokens,
        source: Some(src),
    };
    let has_proc = tokens.iter().any(|t| {
        t.matches_terminal("impl")
            || (t.kind == Kind::Terminal && matches!(t.text.as_str(), KW_FN | HASH))
    });
    let start = if allow_header_only && !has_proc {
        Rule::ModernModuleHeader
    } else {
        Rule::ModernProgram
    };
    let tree = match engine::run_complete(&stream, start) {
        Ok(tree) if errors.is_empty() => tree,
        Ok(_) => return Err(bound(errors, false)),
        Err(failure) => {
            if let Some(at) = failure.too_deep {
                let span = tokens.get(at).map_or(Span::point(src.len()), |t| t.span);
                errors.push(too_deep(span, true));
            } else if !tokens
                .get(failure.at)
                .is_some_and(|t| t.kind == Kind::Error)
            {
                errors.push(syntax(failure.at, &failure.expected, &tokens, src.len()));
            }
            errors.sort_by_key(|d| d.span.start);
            return Err(bound(errors, false));
        }
    };
    let tree = crate::ed2027_lower::normalize(tree, &tokens);
    crate::const_generics_check::validate(&tree, &tokens, &crate::structs::StructLayout::default())
        .map_err(|d| vec![d])?;
    Ok(Parsed {
        tokens,
        tree,
        edition: Some(MODERN_EDITION),
    })
}

pub(crate) fn index(src: &str, tokens: &[Token]) -> Cst {
    let stream = Tokens {
        toks: tokens,
        source: Some(src),
    };
    let header = engine::run(&stream, Rule::ModernModuleHeader, 0).ok();
    let mut at = header.as_ref().map_or(0, |h| h.end);
    let mut kids: Vec<_> = header.into_iter().collect();
    while let Some(token) = tokens.get(at) {
        if token.matches_terminal("impl")
            && let Ok(block) = engine::run(&stream, Rule::ImplBlock, at)
        {
            at = block.end;
            kids.push(block);
            continue;
        }
        if token.matches_terminal(KW_FN) || token.matches_terminal(HASH) {
            let proc = engine::run(&stream, Rule::ModernProcedure, at)
                .or_else(|_| engine::run(&stream, Rule::ModernProcedureHead, at));
            if let Ok(proc) = proc {
                at = proc.end;
                kids.push(proc);
                continue;
            }
        }
        at += 1;
    }
    crate::ed2027_lower::normalize(
        Cst {
            rule: Rule::ModernProgram,
            start: 0,
            end: at,
            kids,
        },
        tokens,
    )
}
