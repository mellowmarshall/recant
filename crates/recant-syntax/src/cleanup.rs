#![doc = "Source rewrites that remove redundant code: an unused `mut` or `let` in an"]
#![doc = "edition 2027 `const fn`, a rotation by a whole multiple of the word width, a"]
#![doc = "`local` block whose variable the body never names, a self-swap, a pair of"]
#![doc = "cancelling swaps, an empty `else` block, a literal match guard, an"]
#![doc = "`assert true`, a double negation, a shift by zero, a `with` block with an"]
#![doc = "empty setup, an algebraic identity term, a comparison against `true` or"]
#![doc = "`false`, a comparison of a place with itself, an idempotent `&` or `|`, a"]
#![doc = "self-cancelling `-` or `^`, a boolean identity operand and a no-op `const fn`"]
#![doc = "assignment. The detection is syntactic and"]
#![doc = "conservative; `recant lint` and the language server check every rewrite"]
#![doc = "again before they offer or apply it."]

use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Token;
use recant_ast::span::Span;

#[doc = "The kind of redundant code that a rewrite removes."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cleanup {
    #[doc = "A `mut` binding or receiver in a `const fn` that no assignment targets."]
    UnusedConstMut,
    #[doc = "`x rotl= k` or `x rotr= k` where `k` is a non-zero multiple of the width of `x`."]
    RedundantRotate,
    #[doc = "A `local` block whose body never names its variable."]
    UnusedLocal,
    #[doc = "A swap whose two operands are the same place."]
    SelfSwap,
    #[doc = "Two adjacent swaps of the same two places."]
    DoubleSwap,
    #[doc = "A `const fn` `let` binding that nothing in its scope names."]
    UnusedConstLet,
    #[doc = "An edition 2027 statement `if` with an empty `else {}` block."]
    EmptyElse,
    #[doc = "An edition 2027 match guard that is always true (`true`) or always false (`false`)."]
    RedundantMatchGuard(bool),
    #[doc = "A runtime `assert` whose condition is always true."]
    RedundantAssert,
    #[doc = "`~~e`, or `!!e` where `e` is already 0 or 1."]
    DoubleNegation,
    #[doc = "A shift by the integer literal zero."]
    ZeroShift,
    #[doc = "An edition 2027 `with` block whose setup is empty."]
    EmptyWith,
    #[doc = "`e + 0`, `e - 0`, `e | 0`, `e ^ 0`, `e * 1`, `e / 1` or a commuted form."]
    IdentityOp,
    #[doc = "A constant `==` or `!=` comparison against `true` or `false`."]
    RedundantBoolCmp,
    #[doc = "A comparison of a place with itself, always true (`true`) or always false (`false`)."]
    SelfComparison(bool),
    #[doc = "`x & x` or `x | x` on a plain place."]
    IdempotentOp,
    #[doc = "A leftmost `x - x` (`false`) or `x ^ x` (`true`) on a plain place."]
    SelfCancel(bool),
    #[doc = "A `&&` operand that is always true or a `||` operand that is always false."]
    RedundantBoolLogic,
    #[doc = "An edition 2027 `const fn` assignment that preserves its target."]
    NoopConstAssign,
}

#[doc = "One redundant construct and the source edit that removes it."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewrite {
    #[doc = "The kind of redundant code."]
    pub cleanup: Cleanup,
    #[doc = "The source of the redundant code."]
    pub span: Span,
    #[doc = "The bytes to replace and their new text, or `None` when no edit is proved safe."]
    pub edit: Option<(Span, String)>,
}

#[doc = "Find every cleanup rewrite in one parsed source file."]
pub fn scan(src: &str, tokens: &[Token], tree: &Cst) -> Vec<Rewrite> {
    let source = Source {
        src,
        tokens,
        modern: crate::edition::is_modern(tokens),
    };
    let mut out = Vec::new();
    if source.modern {
        crate::cleanup_mut::scan(&source, tree, &mut out);
        crate::cleanup_const_let::scan(&source, tree, &mut out);
        crate::cleanup_else::scan(&source, tree, &mut out);
    }
    crate::cleanup_v4::scan(&source, tree, &mut out);
    crate::cleanup_v5::scan(&source, tree, &mut out);
    crate::cleanup_v6::scan(&source, tree, &mut out);
    let mut widths = crate::cleanup_widths::Widths::new(&source, tree);
    scan_node(&source, &mut widths, tree, &mut out);
    out.sort_by_key(|r| (r.span, r.cleanup));
    out
}

fn scan_node(
    source: &Source<'_>,
    widths: &mut crate::cleanup_widths::Widths,
    node: &Cst,
    out: &mut Vec<Rewrite>,
) {
    match node.rule {
        Rule::ConstFunction => return,
        Rule::Procedure => {
            widths.enter();
            for params in children(node, Rule::ParameterList) {
                widths.bind_tree(source, params);
            }
            for child in &node.kids {
                if child.rule != Rule::ParameterList {
                    scan_node(source, widths, child, out);
                }
            }
            widths.leave();
            return;
        }
        Rule::LocalStatement | Rule::ForStatement => {
            widths.enter();
            widths.bind_node(source, node);
            for child in &node.kids {
                scan_node(source, widths, child, out);
            }
            widths.leave();
            return;
        }
        Rule::WithStatement => {
            widths.enter();
            for child in &node.kids {
                scan_node(source, widths, child, out);
            }
            widths.leave();
            return;
        }
        Rule::MatchArm => {
            widths.enter();
            for pattern in children(node, Rule::MatchPattern) {
                widths.bind_pattern(source, pattern);
            }
            for child in &node.kids {
                if child.rule != Rule::MatchPattern {
                    scan_node(source, widths, child, out);
                }
            }
            widths.leave();
            return;
        }
        Rule::ModernIfLet => {
            let mut bodies = children(node, Rule::Statements);
            if let Some(then_body) = bodies.next() {
                widths.enter();
                for pattern in children(node, Rule::MatchPattern) {
                    widths.bind_pattern(source, pattern);
                }
                scan_node(source, widths, then_body, out);
                widths.leave();
            }
            for else_body in bodies {
                scan_node(source, widths, else_body, out);
            }
            return;
        }
        Rule::Statements => {
            let statements: Vec<_> = children(node, Rule::Statement).collect();
            for index in 0..statements.len() {
                crate::cleanup_rotate::check(source, widths, &statements, index, out);
                crate::cleanup_local::check(source, &statements, index, out);
                crate::cleanup_swaps::check(source, &statements, index, out);
                if let Some(first) = statements[index].kids.first()
                    && first.rule == Rule::LetStatement
                {
                    widths.bind_node(source, first);
                }
                scan_node(source, widths, statements[index], out);
            }
            return;
        }
        _ => {}
    }
    for child in &node.kids {
        scan_node(source, widths, child, out);
    }
}

pub(crate) struct Source<'a> {
    pub(crate) src: &'a str,
    pub(crate) tokens: &'a [Token],
    pub(crate) modern: bool,
}

pub(crate) fn children(node: &Cst, rule: Rule) -> impl Iterator<Item = &Cst> {
    node.kids.iter().filter(move |child| child.rule == rule)
}

impl Source<'_> {
    pub(crate) fn span(&self, node: &Cst) -> Span {
        Span::new(
            self.tokens[node.start].span.start,
            self.tokens[node.end - 1].span.end,
        )
    }

    pub(crate) fn words<'b>(&'b self, node: &Cst) -> impl Iterator<Item = &'b str> {
        self.tokens[node.start..node.end]
            .iter()
            .map(|t| t.text.as_str())
    }

    pub(crate) fn comments(&self, span: Span) -> String {
        let mut start = span.start;
        let mut out = String::new();
        let from = self.tokens.partition_point(|t| t.span.start < span.start);
        for token in self.tokens[from..]
            .iter()
            .take_while(|t| t.span.end <= span.end)
        {
            push_comment(&self.src[start..token.span.start], &mut out);
            start = token.span.end;
        }
        push_comment(&self.src[start..span.end], &mut out);
        out
    }

    pub(crate) fn remove(&self, statements: &[&Cst], first: usize, last: usize) -> (Span, String) {
        let mut span = Span::new(
            self.span(statements[first]).start,
            self.span(statements[last]).end,
        );
        if let Some(next) = self.tokens.get(statements[last].end)
            && next.text == ";"
        {
            span.end = next.span.end;
        } else if first > 0
            && let Some(previous) = self.tokens.get(statements[first].start - 1)
            && previous.text == ";"
        {
            span.start = previous.span.start;
        }
        if self.modern && self.comments(span).is_empty() {
            let before = self.src[..span.start].trim_end_matches([' ', '\t']);
            let after = self.src[span.end..].trim_start_matches([' ', '\t']);
            if before.ends_with('\n') && after.starts_with('\n') {
                span = Span::new(before.len(), self.src.len() - after.len() + 1);
            }
        }
        let whole = first == 0 && last + 1 == statements.len();
        let mut replacement = if whole && !self.modern {
            "skip".to_owned()
        } else {
            String::new()
        };
        replacement.push_str(&self.comments(span));
        (span, replacement)
    }
}

fn push_comment(layout: &str, out: &mut String) {
    if let Some(i) = layout.find("//") {
        out.push(' ');
        out.push_str(&layout[i..]);
    }
}
