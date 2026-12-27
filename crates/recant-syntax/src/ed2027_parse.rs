use crate::edition;
use crate::engine::{self, Cst};
use crate::grammar::{HASH, KW_FN, Rule};
use crate::lexer::{Kind, Lexed, Token};
use crate::parse::{Parsed, Tokens, syntax};
use crate::read::too_deep;
use recant_ast::diag::{Diagnostic, bound};
use recant_ast::span::Span;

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
        Ok(tree) => return Err(crate::spatial::lexical_errors(&tokens, &tree, errors)),
        Err(failure) => {
            if !edition::is_spatial(&tokens)
                && let Some(err) = crate::spatial::edition_error(src, &tokens)
            {
                return Err(vec![err]);
            }
            if let Some(at) = failure.too_deep {
                let span = tokens.get(at).map_or(Span::point(src.len()), |t| t.span);
                errors.push(too_deep(span, true));
            } else if !tokens
                .get(failure.at)
                .is_some_and(|t| t.kind == Kind::Error)
            {
                let err_at = crate::ed2027_angles::missing_const_param(&tokens, failure.at)
                    .unwrap_or(failure.at);
                errors.push(syntax(err_at, &failure.expected, &tokens, src.len()));
            }
            errors.sort_by_key(|d| d.span.start);
            return Err(bound(errors, false));
        }
    };
    crate::tuples::check_indices(&tree, &tokens).map_err(|d| vec![d])?;
    let tree = crate::ed2027_lower::normalize(tree, &tokens);
    crate::assoc_consts::check_self_context(&tree, &tokens).map_err(|d| vec![d])?;
    crate::const_generics_check::validate(&tree, &tokens, &crate::structs::StructLayout::default())
        .map_err(|d| vec![d])?;
    let selected = edition::check_leading(&tokens)
        .map_err(|d| vec![d])?
        .map(|ed| ed.name);
    Ok(Parsed {
        tokens,
        tree,
        edition: selected,
        spatial: Default::default(),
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
        if let Some(item) = crate::ed2027_law::index_item(&stream, tokens, at) {
            at = item.end;
            kids.push(item);
            continue;
        }
        if token.matches_terminal("impl")
            && let Some(block) = engine::run(&stream, Rule::ImplBlock, at)
                .ok()
                .or_else(|| partial_impl(&stream, tokens, at))
        {
            at = block.end;
            kids.push(block);
            continue;
        }
        if token.matches_terminal(KW_FN)
            || token.matches_terminal(HASH)
            || (token.matches_terminal("pub")
                && tokens
                    .get(at + 1)
                    .is_some_and(|next| next.matches_terminal(KW_FN)))
        {
            let proc = engine::run(&stream, Rule::ModernProcedure, at)
                .ok()
                .or_else(|| partial_proc(&stream, tokens, at, tokens.len()));
            if let Some(proc) = proc {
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
        if depth == 0
            && token.kind == Kind::Terminal
            && matches!(token.text.as_str(), KW_FN | HASH | "region" | "channel")
            && (index == 0 || tokens[index - 1].text != "const")
        {
            return true;
        }
        match token.text.as_str() {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ if depth == 0 && matches!(token.text.as_str(), "impl" | "law" | "proof") => {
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
    if !tokens.get(at)?.matches_terminal("impl") {
        return None;
    }
    let mut cursor = at + 1;
    let mut kids = Vec::new();
    if let Ok(params) = engine::run(stream, Rule::ConstParameters, cursor) {
        cursor = params.end;
        kids.push(params);
    }
    if let Ok(head) = engine::run(stream, Rule::ImplTraitHeader, cursor) {
        cursor = head.end;
        kids.push(head);
    }
    let ty = engine::run(stream, Rule::ModernType, cursor).ok()?;
    cursor = ty.end;
    kids.push(ty);
    if tokens.get(cursor)?.text != "{" {
        return None;
    }
    let end = block_end(tokens, cursor);
    cursor += 1;
    while cursor < end {
        if let Ok(constant) = engine::run(stream, Rule::ModernConstDeclaration, cursor) {
            cursor = constant.end;
            kids.push(constant);
            continue;
        }
        let token = &tokens[cursor];
        if token.matches_terminal(KW_FN)
            || token.matches_terminal(HASH)
            || (token.matches_terminal("pub")
                && tokens
                    .get(cursor + 1)
                    .is_some_and(|next| next.matches_terminal(KW_FN)))
        {
            if let Ok(proc) = engine::run(stream, Rule::ModernProcedure, cursor) {
                cursor = proc.end;
                kids.push(proc);
                continue;
            }
            if let Some(proc) = partial_proc(stream, tokens, cursor, end) {
                cursor = proc.end;
                kids.push(proc);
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

fn partial_proc(stream: &Tokens<'_>, tokens: &[Token], at: usize, limit: usize) -> Option<Cst> {
    let head = engine::run(stream, Rule::ModernProcedureHead, at).ok()?;
    let (proc_end, body) = if tokens.get(head.end).is_some_and(|t| t.text == "{") {
        let end = block_end(tokens, head.end).min(limit);
        let body = partial_block(stream, tokens, head.end, end);
        (end, Some(body))
    } else {
        (head.end, None)
    };
    let mut kids = vec![head];
    kids.extend(body);
    Some(Cst {
        rule: Rule::ModernProcedure,
        start: at,
        end: proc_end,
        kids,
    })
}

fn partial_block(stream: &Tokens<'_>, tokens: &[Token], open: usize, end: usize) -> Cst {
    let mut stmts = Vec::new();
    let mut cursor = open + 1;
    while cursor < end {
        let token = &tokens[cursor];
        if token.matches_terminal("if")
            && tokens.get(cursor + 1).is_some_and(|t| t.text == "let")
            && let Some(stmt) = partial_if_let(stream, tokens, cursor, end)
        {
            cursor = stmt.end;
            stmts.push(Cst {
                rule: Rule::Statement,
                start: stmt.start,
                end: stmt.end,
                kids: vec![stmt],
            });
            continue;
        }
        if token.matches_terminal("match")
            && let Some(stmt) = partial_match(stream, tokens, cursor, end)
        {
            cursor = stmt.end;
            stmts.push(Cst {
                rule: Rule::Statement,
                start: stmt.start,
                end: stmt.end,
                kids: vec![stmt],
            });
            continue;
        }
        if token.matches_terminal("for")
            && let Some(stmt) = partial_for(stream, tokens, cursor, end)
        {
            cursor = stmt.end;
            stmts.push(Cst {
                rule: Rule::Statement,
                start: stmt.start,
                end: stmt.end,
                kids: vec![stmt],
            });
            continue;
        }
        if token.matches_terminal("local") {
            let mut at = cursor + 1;
            let mut kids = Vec::new();
            if tokens.get(at).is_some_and(|t| t.matches_terminal("secret")) {
                kids.push(Cst {
                    rule: Rule::SecretQualifier,
                    start: at,
                    end: at + 1,
                    kids: Vec::new(),
                });
                at += 1;
            }
            if tokens.get(at).is_some_and(|t| t.kind == Kind::Identifier)
                && tokens.get(at + 1).is_some_and(|t| t.text == ":")
                && let Ok(ty) = engine::run(stream, Rule::ModernType, at + 2)
                && let Some((body_at, init)) = local_body(stream, tokens, ty.end)
            {
                let body_end = block_end(tokens, body_at).min(end);
                let inner = partial_block(stream, tokens, body_at, body_end);
                kids.push(Cst {
                    rule: Rule::Identifier,
                    start: at,
                    end: at + 1,
                    kids: Vec::new(),
                });
                kids.push(ty);
                kids.extend(init);
                kids.push(inner);
                let local = Cst {
                    rule: Rule::LocalStatement,
                    start: cursor,
                    end: body_end,
                    kids,
                };
                stmts.push(Cst {
                    rule: Rule::Statement,
                    start: cursor,
                    end: body_end,
                    kids: vec![local],
                });
                cursor = body_end;
                continue;
            }
        }
        if token.matches_terminal("with") && tokens.get(cursor + 1).is_some_and(|t| t.text == "{") {
            let setup_end = block_end(tokens, cursor + 1).min(end);
            let setup = partial_block(stream, tokens, cursor + 1, setup_end);
            let mut do_at = setup_end;
            if tokens.get(do_at).is_some_and(|t| t.matches_terminal("do")) {
                do_at += 1;
            }
            let (with_end, kids) = if tokens.get(do_at).is_some_and(|t| t.text == "{") {
                let with_end = block_end(tokens, do_at).min(end);
                let body = partial_block(stream, tokens, do_at, with_end);
                (with_end, vec![setup, body])
            } else {
                (setup_end, vec![setup])
            };
            let with = Cst {
                rule: Rule::WithStatement,
                start: cursor,
                end: with_end,
                kids,
            };
            stmts.push(Cst {
                rule: Rule::Statement,
                start: cursor,
                end: with_end,
                kids: vec![with],
            });
            cursor = with_end;
            continue;
        }
        if token.matches_terminal("let")
            && let Ok(stmt) = engine::run(stream, Rule::ModernLet, cursor)
        {
            let stmt_end = stmt.end;
            stmts.push(Cst {
                rule: Rule::Statement,
                start: cursor,
                end: stmt_end,
                kids: vec![stmt],
            });
            cursor = stmt_end;
            continue;
        }
        cursor += 1;
    }
    Cst {
        rule: Rule::Statements,
        start: open,
        end,
        kids: stmts,
    }
}

fn partial_for(stream: &Tokens<'_>, tokens: &[Token], start: usize, limit: usize) -> Option<Cst> {
    let name = engine::run(stream, Rule::Identifier, start + 1).ok()?;
    if !tokens.get(name.end)?.matches_terminal("in") {
        return None;
    }
    let range = engine::run(stream, Rule::ModernForRange, name.end + 1).ok()?;
    if tokens.get(range.end)?.text != "{" {
        return None;
    }
    let end = block_end(tokens, range.end).min(limit);
    let body = partial_block(stream, tokens, range.end, end);
    let mut kids = vec![name];
    kids.extend(range.kids);
    kids.push(body);
    Some(Cst {
        rule: Rule::ForStatement,
        start,
        end,
        kids,
    })
}

fn partial_if_let(
    stream: &Tokens<'_>,
    tokens: &[Token],
    start: usize,
    limit: usize,
) -> Option<Cst> {
    if let Ok(stmt) = engine::run(stream, Rule::ModernIfLet, start) {
        return Some(stmt);
    }
    let pattern = engine::run(stream, Rule::ModernMatchPattern, start + 2).ok()?;
    if tokens.get(pattern.end)?.text != "=" {
        return None;
    }
    let subject = engine::run(stream, Rule::ArrayElement, pattern.end + 1)
        .or_else(|_| engine::run(stream, Rule::Place, pattern.end + 1))
        .ok()?;
    if tokens.get(subject.end)?.text != "{" {
        return None;
    }
    let end = block_end(tokens, subject.end).min(limit);
    let body = partial_block(stream, tokens, subject.end, end);
    Some(Cst {
        rule: Rule::ModernIfLet,
        start,
        end,
        kids: vec![pattern, subject, body],
    })
}

fn partial_match(stream: &Tokens<'_>, tokens: &[Token], start: usize, limit: usize) -> Option<Cst> {
    if let Ok(stmt) = engine::run(stream, Rule::ModernMatch, start) {
        return Some(stmt);
    }
    let subject = engine::run(stream, Rule::Expression, start + 1).ok()?;
    if tokens.get(subject.end)?.text != "{" {
        return None;
    }
    let end = block_end(tokens, subject.end).min(limit);
    let mut cursor = subject.end + 1;
    let mut kids = vec![subject];
    while cursor < end {
        if let Ok(arm) = engine::run(stream, Rule::ModernMatchArm, cursor) {
            cursor = arm.end;
            kids.push(arm);
            continue;
        }
        let Ok(pattern) = engine::run(stream, Rule::ModernMatchPattern, cursor) else {
            cursor += 1;
            continue;
        };
        let arrow = (pattern.end..end)
            .take_while(|&at| !matches!(tokens[at].text.as_str(), "{" | "}" | ","))
            .find(|&at| tokens[at].text == "=>");
        let Some(open) = arrow
            .map(|at| at + 1)
            .filter(|&at| at < end && tokens[at].text == "{")
        else {
            cursor += 1;
            continue;
        };
        let arm_end = block_end(tokens, open).min(end);
        let mut arm = vec![pattern];
        if open - 1 > arm[0].end {
            arm.push(Cst {
                rule: Rule::MatchGuard,
                start: arm[0].end,
                end: open - 1,
                kids: Vec::new(),
            });
        }
        arm.push(partial_block(stream, tokens, open, arm_end));
        kids.push(Cst {
            rule: Rule::ModernMatchArm,
            start: cursor,
            end: arm_end,
            kids: arm,
        });
        cursor = arm_end;
    }
    Some(Cst {
        rule: Rule::ModernMatch,
        start,
        end,
        kids,
    })
}

fn local_body(stream: &Tokens<'_>, tokens: &[Token], at: usize) -> Option<(usize, Option<Cst>)> {
    if tokens.get(at)?.text == "{" {
        return Some((at, None));
    }
    if tokens.get(at)?.text != "=" {
        return None;
    }
    for rule in [Rule::ConstArrayValue, Rule::Expression] {
        if let Ok(init) = engine::run(stream, rule, at + 1)
            && tokens.get(init.end).is_some_and(|t| t.text == "{")
        {
            return Some((init.end, Some(init)));
        }
    }
    None
}
