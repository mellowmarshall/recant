#![doc = "Elaborate channels to typed arrays, reversible index updates and word exchanges."]

use crate::arrays::ArrayAccessKind;
use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::spatial::{Channel, Operation, SpatialGraph};
use crate::spatial_check::ownership;
use crate::type_alias::{scalar, token_node};
use crate::wide_stmt::core;
use crate::wide64::{bin, lit, var};
use recant_ast::ast::{BinOp, Expr, MemOp, Name, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::BTreeMap;

const PREFIX: &str = "$stream$";

pub(crate) fn channel_storage(name: &str) -> bool {
    name.starts_with(PREFIX)
}

fn key(channel: &str, field: &str) -> String {
    format!("{PREFIX}{channel}${field}")
}

/// The output instruction preserves its operand. A receipt array retains
/// those words so that the channel slot and transfer temporary are both
/// reusable. The schedule supplies the maximum number of commits.
pub(crate) fn storage(
    header: &mut Cst,
    tokens: &mut Vec<Token>,
    graph: &SpatialGraph,
    commits: &BTreeMap<String, u32>,
) -> Result<(), Diagnostic> {
    let mut words = 0u32;
    for ch in &graph.channels {
        let mut receipts = commits.get(&ch.name).copied().unwrap_or(0);
        if ch.sites.iter().any(|s| s.operation == Operation::Commit) {
            receipts = receipts.max(1);
        }
        words = ch
            .capacity
            .checked_add(receipts)
            .and_then(|n| n.checked_mul(ch.element.words()))
            .and_then(|n| words.checked_add(n))
            .ok_or_else(|| {
                Diagnostic::new(
                    Code::InvalidChannelSpec,
                    ch.span,
                    "channel storage exceeds the address space",
                )
            })?;
        let mut field = |name: &str, len| header.kids.push(declare(tokens, ch, name, len));
        field("buf", Some(ch.capacity));
        field("head", None);
        field("tail", None);
        field("count", None);
        if receipts > 0 {
            field("receipts", Some(receipts));
            field("written", None);
        }
    }
    Ok(())
}

fn declare(tokens: &mut Vec<Token>, ch: &Channel, field: &str, len: Option<u32>) -> Cst {
    let span = ch.span;
    let start = tokens.len();
    let id = token_node(
        tokens,
        Identifier,
        key(&ch.name, field),
        Kind::Identifier,
        span,
    );
    let mut parts = vec![id];
    let rule = if let Some(n) = len {
        let elem = Rule::ALL
            .into_iter()
            .find(|&rule| crate::types::ScalarType::from_rule(rule) == Some(ch.element))
            .expect("scalar type");
        parts.push(scalar(tokens, elem, span));
        let size = token_node(tokens, Number, n.to_string(), Kind::Number(n), span);
        parts.push(Cst {
            rule: ConstWord,
            start: size.start,
            end: size.end,
            kids: vec![size],
        });
        ArrayDeclaration
    } else {
        parts.push(scalar(tokens, TypeU32, span));
        VariableDeclaration
    };
    let end = tokens.len();
    Cst {
        rule: Declaration,
        start,
        end,
        kids: vec![Cst {
            rule,
            start,
            end,
            kids: parts,
        }],
    }
}

fn exchange(out: &mut Vec<RawStmt>, words: &[Name], array: &Name, index: Expr, span: Span) {
    for (lane, word) in words.iter().enumerate() {
        out.push(RawStmt::ArrayAccess {
            kind: ArrayAccessKind::Mem {
                op: MemOp::Exch,
                x: word.clone(),
                lane: lane as u32,
            },
            array: array.clone(),
            index: index.clone(),
            inverted: false,
            span,
        });
    }
}

/// The wrapping path enters at N-1 and exits at zero. The inverse
/// selects the correct path from the exit assertion alone.
fn advance(index: &Name, capacity: u32, span: Span) -> RawStmt {
    let equals = |n| bin(BinOp::Eq, var(index), lit(n, span), span);
    RawStmt::If {
        for_bounds: false,
        c: equals(capacity - 1),
        t: vec![desugar::update(
            UpdateOp::Sub,
            index,
            lit(capacity - 1, span),
            span,
        )],
        f: vec![desugar::update(UpdateOp::Add, index, lit(1, span), span)],
        d: Some(equals(0)),
        fi_span: span,
        span,
    }
}

impl Reader<'_> {
    pub(crate) fn channel_stmt(&self, node: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(node);
        let channel = self.name(kids(node, Identifier)[0])?;
        let field = |name| Name {
            text: key(&channel.text, name),
            span,
        };
        let buffer = field("buf");
        let (capacity, element) = self
            .locals
            .borrow()
            .arrays
            .get(&buffer.text)
            .copied()
            .ok_or_else(|| ownership(channel.span, "channel storage is unavailable"))?;
        let send = self.toks[node.start].text == "send";
        let commit = self.toks[node.start].text == "commit";
        let count = field("count");
        let cursor = field(if send { "tail" } else { "head" });
        let room = if send {
            bin(BinOp::Lt, var(&count), lit(capacity, span), span)
        } else {
            bin(BinOp::Lt, lit(0, span), var(&count), span)
        };
        self.record_assert_trap(span);
        let mut out = vec![desugar::assert(room, span)];
        let mut target = None;
        let words = if let Some(place) = node
            .kids
            .iter()
            .find(|k| matches!(k.rule, Place | ArrayElement))
        {
            let (name, ty) = if place.rule == Place {
                self.write_place(place)?
            } else {
                let (array, ty, index) = self.array_element(place)?;
                target = Some((array.clone(), index));
                (array, ty)
            };
            let locals = self.locals.borrow();
            if locals.is_secret(&name.text) || element.is_wide() && locals.is_wide_secret(&name) {
                return Err(ownership(
                    name.span,
                    "a channel cannot transfer secret data",
                ));
            }
            if ty != Some(element) {
                return Err(ownership(
                    name.span,
                    format!(
                        "channel `{}` requires an exclusive {} place",
                        channel.text,
                        element.name()
                    ),
                ));
            }
            if target.is_none() {
                locals.callable_words(&name, element)
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let indexed = target.is_some();
        let words = if words.is_empty() {
            (0..element.words())
                .map(|_| self.locals.borrow_mut().fresh_temp("_transfer", span))
                .collect::<Vec<_>>()
        } else {
            words
        };
        let zeros = || words.iter().map(|w| desugar::zero(w, span));
        if !send || indexed {
            out.extend(zeros());
        }
        if let Some((array, index)) = &target {
            exchange(&mut out, &words, array, index.clone(), span);
            if !send {
                out.extend(zeros());
            }
        }
        exchange(&mut out, &words, &buffer, var(&cursor), span);
        if !send && let Some((array, index)) = target {
            exchange(&mut out, &words, &array, index, span);
        }
        out.push(advance(&cursor, capacity, span));
        let delta = if send { UpdateOp::Add } else { UpdateOp::Sub };
        out.push(desugar::update(delta, &count, lit(1, span), span));
        if commit {
            for word in &words {
                out.push(core(StmtKind::OutCommit(word.clone()), span));
            }
            let written = field("written");
            exchange(&mut out, &words, &field("receipts"), var(&written), span);
            out.push(desugar::update(UpdateOp::Add, &written, lit(1, span), span));
        }
        if send || commit || indexed {
            out.extend(zeros());
        }
        Ok(out)
    }
}
