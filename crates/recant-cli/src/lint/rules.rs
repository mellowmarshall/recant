use super::{
    Checked, Edit, Finding, Rule, algebraic, burn, cleanup, fix, modern, statement_edit, uncompute,
};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;
use recant_syntax::lexer::{Kind, Token};
use recant_syntax::parse::concrete;
use std::collections::BTreeMap;
use std::path::Path;

pub(super) struct Candidates {
    pub(super) findings: Vec<Finding>,
    pub(super) burns: BTreeMap<Span, burn::Proof>,
}

pub(super) fn scan(path: &Path, src: &str, checked: &Checked) -> Candidates {
    let mut candidates = Candidates {
        findings: Vec::new(),
        burns: burn::prove(&checked.ast),
    };
    let Ok((tokens, tree)) = concrete(src) else {
        return candidates;
    };
    let source = Surface {
        src,
        tokens: &tokens,
        modern: recant_syntax::edition::is_modern(&tokens),
    };
    let uncompute = uncompute::Analyzer::new(&source, &tree, &checked.consts);
    let mut nodes = vec![&tree];
    while let Some(node) = nodes.pop() {
        match node.rule {
            Syntax::IfStatement | Syntax::LocalStatement => {
                let valid = |finding: &Finding| {
                    finding.edit.as_ref().is_some_and(|edit| {
                        checked
                            .recheck(path, &edit.apply(src), false)
                            .is_ok_and(|next| fix::same_control_and_data(checked, &next))
                    })
                };
                let found = if node.rule == Syntax::IfStatement {
                    source.redundant_fi(node).filter(valid)
                } else if !source.modern {
                    source.manual_uncompute(node, &uncompute, &valid)
                } else {
                    None
                };
                candidates.findings.extend(found);
            }
            Syntax::Statements => {
                let checks = |edit: &Edit| checked.recheck(path, &edit.apply(src), false).is_ok();
                source.burns(node, &mut candidates, &checks);
                algebraic::scan(&source, node, &mut candidates.findings);
            }
            _ => {}
        }
        nodes.extend(node.kids.iter().rev());
    }
    if source.modern {
        modern::scan(
            path,
            &source,
            &tree,
            &uncompute,
            checked,
            &mut candidates.findings,
        );
    }
    cleanup::scan(path, src, &tokens, &tree, checked, &mut candidates.findings);
    let effects = algebraic::effects(&checked.ast);
    candidates.findings.retain(|finding| {
        !matches!(finding.rule, Rule::ZeroUpdate | Rule::InversePair)
            || !effects
                .iter()
                .any(|effect| finding.span.start <= effect.start && effect.end <= finding.span.end)
    });
    candidates.findings.sort_by_key(|f| (f.span, f.rule));
    candidates
}

pub(super) struct Surface<'a> {
    pub(super) src: &'a str,
    pub(super) tokens: &'a [Token],
    pub(super) modern: bool,
}

pub(super) fn children(node: &Cst, rule: Syntax) -> impl Iterator<Item = &Cst> {
    node.kids.iter().filter(move |child| child.rule == rule)
}

impl Surface<'_> {
    pub(super) fn span(&self, node: &Cst) -> Span {
        Span::new(
            self.tokens[node.start].span.start,
            self.tokens[node.end - 1].span.end,
        )
    }

    pub(super) fn text(&self, node: &Cst) -> &str {
        let span = self.span(node);
        &self.src[span.start..span.end]
    }

    pub(super) fn words(&self, node: &Cst) -> impl Iterator<Item = &str> {
        self.tokens[node.start..node.end]
            .iter()
            .map(|t| t.text.as_str())
    }

    pub(super) fn comments(&self, span: Span) -> String {
        let mut start = span.start;
        let mut out = String::new();
        let from = self.tokens.partition_point(|t| t.span.start < start);
        for token in self.tokens[from..]
            .iter()
            .take_while(|t| t.span.end <= span.end)
        {
            let layout = &self.src[start..token.span.start];
            if let Some(i) = layout.find("//") {
                out.push(' ');
                out.push_str(&layout[i..]);
            }
            start = token.span.end;
        }
        let layout = &self.src[start..span.end];
        if let Some(i) = layout.find("//") {
            out.push(' ');
            out.push_str(&layout[i..]);
        }
        out
    }

    fn redundant_fi(&self, node: &Cst) -> Option<Finding> {
        let [cond, exit]: [&Cst; 2] = children(node, Syntax::Expression)
            .collect::<Vec<_>>()
            .try_into()
            .ok()?;
        if !self.words(cond).eq(self.words(exit)) {
            return None;
        }
        let span = self.span(exit);
        let fi = self.tokens.get(exit.start.checked_sub(1)?)?;
        let space = &self.src[fi.span.end..span.start];
        let start = if self.modern {
            let trimmed = self.src[..fi.span.start].trim_end_matches([' ', '\t']);
            if let Some(prev) = trimmed.strip_suffix("\r\n") {
                prev.len()
            } else if let Some(prev) = trimmed.strip_suffix('\n') {
                prev.len()
            } else {
                trimmed.len()
            }
        } else if space.contains("//") {
            span.start
        } else {
            fi.span.end
        };
        Some(Finding {
            rule: Rule::RedundantFi,
            span,
            message: "Both arms preserve the words read by the entry condition".into(),
            suggestion: "Omit the repeated exit assertion".into(),
            edit: Some(Edit {
                span: Span::new(start, span.end),
                replacement: self.comments(Span::new(start, span.end)),
            }),
        })
    }

    pub(super) fn manual_uncompute(
        &self,
        node: &Cst,
        uncompute: &uncompute::Analyzer<'_>,
        valid: &impl Fn(&Finding) -> bool,
    ) -> Option<Finding> {
        let [init, close]: [&Cst; 2] = children(node, Syntax::Expression)
            .collect::<Vec<_>>()
            .try_into()
            .ok()?;
        if !self.words(init).eq(self.words(close)) {
            return None;
        }
        let body = children(node, Syntax::Statements).next()?;
        let statements: Vec<_> = children(body, Syntax::Statement).collect();
        if statements.len() < 3 {
            return None;
        }
        let split = (0..(statements.len() - 1) / 2 + 1)
            .take_while(|i| {
                *i == 0 || self.inverse(statements[i - 1], statements[statements.len() - i])
            })
            .last()?;
        if split == 0 {
            return None;
        }
        let name = children(node, Syntax::Identifier).next()?;
        let operand = self.let_operand(init, name, statements[0])?;
        let (setup_stmts, body_stmts) = if self.modern {
            (&[][..], &statements[1..statements.len() - 1])
        } else {
            (
                &statements[1..split],
                &statements[split..statements.len() - split],
            )
        };
        if !uncompute.with_setup_safe(node, name, operand, setup_stmts, body_stmts) {
            return None;
        }
        let finding = self.with_block(node, &statements, init, name, split, operand);
        valid(&finding).then_some(finding)
    }

    fn let_operand<'a>(&self, init: &Cst, name: &Cst, first: &'a Cst) -> Option<&'a Cst> {
        if init.end != init.start + 1 || self.tokens[init.start].kind != Kind::Number(0) {
            return None;
        }
        let [update] = first.kids.as_slice() else {
            return None;
        };
        if update.rule != Syntax::Update {
            return None;
        }
        let place = children(update, Syntax::Place).next()?;
        if self.words(place).eq(self.words(name)) && self.tokens[place.end].text == "^=" {
            return children(update, Syntax::Expression).next();
        }
        None
    }

    fn with_block(
        &self,
        node: &Cst,
        statements: &[&Cst],
        init: &Cst,
        name: &Cst,
        split: usize,
        absorbed: &Cst,
    ) -> Finding {
        if self.modern {
            return modern::with_setup(self, node, statements, init, absorbed);
        }
        let qualifier = children(node, Syntax::SecretQualifier)
            .next()
            .map(|q| format!("{} ", self.text(q)))
            .unwrap_or_default();
        let ty = children(node, Syntax::ScalarType)
            .next()
            .map(|t| format!(": {}", self.text(t)))
            .unwrap_or_default();
        let span = self.span(node);
        let do_token = &self.tokens[init.end];
        let kept_from = self.tokens[statements[0].end].span.end;
        let first_body = statements[split];
        let body_end = self.span(statements[statements.len() - split - 1]).end;
        let mut replacement = format!(
            "with let {qualifier}{}{ty} = {}",
            self.text(name),
            self.text(absorbed)
        );
        let start_line = self.src[..span.start]
            .rsplit_once(['\r', '\n'])
            .map_or(0, |(s, _)| s.len() + 1);
        let indent = &self.src[start_line..span.start];
        let newline = if self.text(node).contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let indent: String = indent.chars().take_while(|c| c.is_whitespace()).collect();
        let multiline = self.text(node).contains('\n');
        let boundary = if multiline {
            format!("{newline}{indent}")
        } else {
            " ".into()
        };
        if split > 1 {
            replacement.push(';');
            let setup_end = self.span(statements[split - 1]).end;
            let separator = &self.tokens[first_body.start - 1];
            replacement.push_str(&self.src[kept_from..setup_end]);
            replacement.push_str(&self.src[setup_end..separator.span.start]);
            replacement.push_str(&boundary);
            replacement.push_str("do");
            replacement.push_str(&self.src[separator.span.end..body_end]);
        } else {
            replacement.push_str(" do");
            replacement.push_str(&self.src[kept_from..body_end]);
        }
        let operand = self.span(absorbed);
        replacement.push_str(&self.comments(Span::new(do_token.span.end, operand.start)));
        replacement.push_str(&self.comments(Span::new(operand.end, kept_from)));
        replacement.push_str(&self.comments(Span::new(span.start, self.span(init).start)));
        replacement.push_str(&self.comments(Span::new(self.span(init).end, do_token.span.end)));
        replacement.push_str(&self.comments(Span::new(body_end, span.end)));
        replacement.push_str(&boundary);
        replacement.push_str("end");
        Finding {
            rule: Rule::ManualUncompute,
            span,
            message: format!(
                "The local {} and its setup can uncompute automatically",
                self.text(name)
            ),
            suggestion: "Use a with block and a let temporary".into(),
            edit: Some(Edit { span, replacement }),
        }
    }

    fn inverse(&self, setup: &Cst, undo: &Cst) -> bool {
        let (a, b) = (&setup.kids[0], &undo.kids[0]);
        match (a.rule, b.rule) {
            (Syntax::IfStatement, Syntax::IfStatement)
            | (Syntax::LoopStatement, Syntax::LoopStatement) => {
                let conditions = |n| children(n, Syntax::Expression).collect::<Vec<_>>();
                let (ac, bc) = (conditions(a), conditions(b));
                let (ae, ax) = (ac[0], *ac.last().unwrap());
                let (be, bx) = (bc[0], *bc.last().unwrap());
                let (mut ab, mut bb) = (
                    children(a, Syntax::Statements),
                    children(b, Syntax::Statements),
                );
                self.words(ae).eq(self.words(bx))
                    && self.words(ax).eq(self.words(be))
                    && ab
                        .by_ref()
                        .zip(bb.by_ref())
                        .all(|(a, b)| self.inverse_sequence(a, b))
                    && children(a, Syntax::Statements).count()
                        == children(b, Syntax::Statements).count()
                    && children(a, Syntax::LoopClause).next().is_none()
                    && children(b, Syntax::LoopClause).next().is_none()
            }
            (Syntax::LocalStatement, Syntax::LocalStatement) => {
                let (ax, bx): (Vec<_>, Vec<_>) = (
                    children(a, Syntax::Expression).collect(),
                    children(b, Syntax::Expression).collect(),
                );
                let (ab, bb) = (
                    children(a, Syntax::Statements).next(),
                    children(b, Syntax::Statements).next(),
                );
                self.words(ax[0]).eq(self.words(bx[1]))
                    && self.words(ax[1]).eq(self.words(bx[0]))
                    && [
                        Syntax::Identifier,
                        Syntax::ScalarType,
                        Syntax::SecretQualifier,
                    ]
                    .into_iter()
                    .all(|rule| {
                        children(a, rule)
                            .flat_map(|n| self.words(n))
                            .eq(children(b, rule).flat_map(|n| self.words(n)))
                    })
                    && ab.zip(bb).is_some_and(|(a, b)| self.inverse_sequence(a, b))
            }
            (Syntax::WithStatement, Syntax::WithStatement) => {
                let (mut ab, mut bb) = (
                    children(a, Syntax::Statements),
                    children(b, Syntax::Statements),
                );
                ab.next()
                    .zip(bb.next())
                    .is_some_and(|(a, b)| self.words(a).eq(self.words(b)))
                    && ab
                        .next()
                        .zip(bb.next())
                        .is_some_and(|(a, b)| self.inverse_sequence(a, b))
            }
            (
                Syntax::Update
                | Syntax::ArrayUpdate
                | Syntax::CallStatement
                | Syntax::UncallStatement,
                _,
            )
            | (
                Syntax::Swap
                | Syntax::SkipStatement
                | Syntax::AssertStatement
                | Syntax::MemoryExchange
                | Syntax::MemoryXor
                | Syntax::ArrayExchange
                | Syntax::ArrayXor,
                _,
            ) => self
                .words(a)
                .map(|token| match token {
                    "+=" => "-=",
                    "-=" => "+=",
                    "rotl=" => "rotr=",
                    "rotr=" => "rotl=",
                    "call" => "uncall",
                    "uncall" => "call",
                    other => other,
                })
                .eq(self.words(b)),
            _ => false,
        }
    }

    fn inverse_sequence(&self, a: &Cst, b: &Cst) -> bool {
        let a: Vec<_> = children(a, Syntax::Statement).collect();
        let b: Vec<_> = children(b, Syntax::Statement).collect();
        a.len() == b.len()
            && a.into_iter()
                .zip(b.into_iter().rev())
                .all(|(a, b)| self.inverse(a, b))
    }

    fn burns(&self, body: &Cst, candidates: &mut Candidates, checks: &impl Fn(&Edit) -> bool) {
        let stmts: Vec<_> = children(body, Syntax::Statement).collect();
        for (index, stmt) in stmts.iter().enumerate() {
            let node = &stmt.kids[0];
            if node.rule != Syntax::BurnStatement {
                continue;
            }
            let span = self.span(node);
            let Some(proof) = candidates.burns.get(&span) else {
                continue;
            };
            let place = self.text(children(node, Syntax::Place).next().unwrap());
            let (edit_span, replacement, message, suggestion) =
                if let Some((op, expr)) = proof.source_operand() {
                    let Some(expr) = self.src.get(expr.start..expr.end) else {
                        continue;
                    };
                    (
                        span,
                        format!("{place} {op} {expr}{}", self.comments(span)),
                        format!("{place} can be restored to zero by reversing its last update"),
                        "Reverse the update to clear the word",
                    )
                } else {
                    let edit = statement_edit::remove(self, &stmts, index, index);
                    (
                        edit.span,
                        edit.replacement,
                        format!("{place} already holds zero"),
                        "Remove the burn",
                    )
                };
            let edit = Edit {
                span: edit_span,
                replacement,
            };
            if proof.source_operand().is_some() && !checks(&edit) {
                continue;
            }
            candidates.findings.push(Finding {
                rule: Rule::AvoidableBurn,
                span,
                message,
                suggestion: suggestion.into(),
                edit: Some(edit),
            });
        }
    }
}
