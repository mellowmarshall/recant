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
    let start = if allow_header_only && !has_modern_item(&tokens) {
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
            && let Some(block) = engine::run(&stream, Rule::ImplBlock, at)
                .ok()
                .or_else(|| partial_impl(&stream, tokens, at))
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

fn has_modern_item(tokens: &[Token]) -> bool {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        if token.kind == Kind::Terminal && matches!(token.text.as_str(), KW_FN | HASH) {
            return true;
        }
        match token.text.as_str() {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ if depth == 0
                && token.matches_terminal("impl")
                && tokens
                    .get(index + 1)
                    .is_some_and(|t| t.kind == Kind::Identifier)
                && tokens.get(index + 2).is_some_and(|t| t.text == "{") =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn block_end(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "{" => depth += 1,
            "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn partial_impl(stream: &Tokens<'_>, tokens: &[Token], at: usize) -> Option<Cst> {
    if !tokens.get(at)?.matches_terminal("impl")
        || !tokens
            .get(at + 1)
            .is_some_and(|t| t.kind == Kind::Identifier)
        || !tokens.get(at + 2).is_some_and(|t| t.text == "{")
    {
        return None;
    }
    let end = block_end(tokens, at + 2);
    let mut kids = vec![Cst {
        rule: Rule::Identifier,
        start: at + 1,
        end: at + 2,
        kids: Vec::new(),
    }];
    let mut cursor = at + 3;
    while cursor < end {
        let token = &tokens[cursor];
        if token.matches_terminal(KW_FN) || token.matches_terminal(HASH) {
            if let Ok(proc) = engine::run(stream, Rule::ModernProcedure, cursor) {
                cursor = proc.end;
                kids.push(proc);
                continue;
            }
            if let Ok(head) = engine::run(stream, Rule::ModernProcedureHead, cursor) {
                let proc_end = if tokens.get(head.end).is_some_and(|t| t.text == "{") {
                    block_end(tokens, head.end).min(end)
                } else {
                    head.end
                };
                cursor = proc_end;
                kids.push(Cst {
                    rule: Rule::ModernProcedure,
                    start: head.start,
                    end: proc_end,
                    kids: vec![head],
                });
                continue;
            }
        }
        cursor += 1;
    }
    Some(Cst {
        rule: Rule::ImplBlock,
        start: at,
        end,
        kids,
    })
}
