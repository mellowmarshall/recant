use super::rules::children;
use super::uncompute::{Analyzer, Context};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;
use recant_syntax::lexer::Kind;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConstKind {
    Scalar,
    Array1d,
    ArrayMulti,
    Record,
    RecordArray,
    Unknown,
}

impl Analyzer<'_> {
    pub(super) fn has_runtime_array_read(&self, node: &Cst, ctx: &Context) -> bool {
        match node.rule {
            Syntax::ByteLiteralRead
            | Syntax::ScalarLimit
            | Syntax::VariantTag
            | Syntax::ConstCall
            | Syntax::OldValue => false,
            Syntax::ByteLength => children(node, Syntax::ArrayElement).next().is_some(),
            Syntax::ArrayRead => !children(node, Syntax::ArrayElement)
                .next()
                .is_some_and(|el| self.is_static_const_read(el, ctx)),
            Syntax::ArrayElement => !self.is_static_const_read(node, ctx),
            _ => node
                .kids
                .iter()
                .any(|child| self.has_runtime_array_read(child, ctx)),
        }
    }

    fn is_static_const_read(&self, el: &Cst, ctx: &Context) -> bool {
        let Some(place) = children(el, Syntax::Place).next() else {
            return false;
        };
        let path = self.place_path(place);
        let Some(root) = path.first() else {
            return false;
        };
        let Some(kind) = self.const_kind(root, ctx) else {
            return false;
        };
        let indices: Vec<_> = children(el, Syntax::Expression).collect();
        if indices.is_empty() || !indices.iter().all(|idx| self.is_const_expr(idx, ctx)) {
            return false;
        }
        let has_fields = children(el, Syntax::Identifier).next().is_some();
        match kind {
            ConstKind::Array1d => path.len() == 1 && indices.len() == 1 && !has_fields,
            ConstKind::Record => path.len() > 1,
            ConstKind::RecordArray => path.len() == 1,
            ConstKind::Scalar | ConstKind::ArrayMulti | ConstKind::Unknown => false,
        }
    }

    fn is_const_expr(&self, node: &Cst, ctx: &Context) -> bool {
        match node.rule {
            Syntax::Number
            | Syntax::CharacterLiteral
            | Syntax::ScalarLimit
            | Syntax::VariantTag
            | Syntax::ConstCall => true,
            Syntax::ByteLiteralRead | Syntax::DeclassifyValue => children(node, Syntax::Expression)
                .next()
                .is_some_and(|expr| self.is_const_expr(expr, ctx)),
            Syntax::ByteLength => children(node, Syntax::ArrayElement).next().is_none(),
            Syntax::Place => self.is_const_place(node, ctx),
            Syntax::ArrayRead => children(node, Syntax::ArrayElement)
                .next()
                .is_some_and(|el| self.is_static_const_read(el, ctx)),
            Syntax::ArrayElement => self.is_static_const_read(node, ctx),
            Syntax::Product => self.is_const_product(node, ctx),
            Syntax::Cast => node
                .kids
                .first()
                .is_some_and(|child| self.is_const_expr(child, ctx)),
            Syntax::Unary => {
                let mut count = 0;
                for child in node
                    .kids
                    .iter()
                    .filter(|k| k.rule != Syntax::PrefixOperator && k.rule.terminal().is_none())
                {
                    count += 1;
                    if !self.is_const_expr(child, ctx) {
                        return false;
                    }
                }
                count > 0
            }
            Syntax::Primary => {
                if node
                    .kids
                    .iter()
                    .any(|k| k.rule == Syntax::ConstPostfixSuffix)
                {
                    return false;
                }
                let mut sub = node.kids.iter().filter(|k| k.rule.terminal().is_none());
                let Some(first) = sub.next() else {
                    return false;
                };
                sub.next().is_none() && self.is_const_expr(first, ctx)
            }
            Syntax::Expression
            | Syntax::Conjunction
            | Syntax::Comparison
            | Syntax::BitOr
            | Syntax::BitXor
            | Syntax::BitAnd
            | Syntax::Shift
            | Syntax::Sum => {
                let mut count = 0;
                for child in node.kids.iter().filter(|k| {
                    k.rule.terminal().is_none()
                        && !matches!(
                            k.rule,
                            Syntax::LogicalOr
                                | Syntax::LogicalAnd
                                | Syntax::ComparisonOperator
                                | Syntax::Or
                                | Syntax::Xor
                                | Syntax::And
                                | Syntax::ShiftOperator
                                | Syntax::SumOperator
                        )
                }) {
                    count += 1;
                    if !self.is_const_expr(child, ctx) {
                        return false;
                    }
                }
                count > 0
            }
            _ => false,
        }
    }

    fn is_const_product(&self, node: &Cst, ctx: &Context) -> bool {
        let mut saw_operand = false;
        let mut need_nonzero = false;
        for child in &node.kids {
            if child.rule == Syntax::ProductOperator {
                match self.source.text(child) {
                    "*" => need_nonzero = false,
                    "/" | "%" => need_nonzero = true,
                    _ => return false,
                }
                continue;
            }
            if child.rule.terminal().is_some() {
                continue;
            }
            saw_operand = true;
            if !self.is_const_expr(child, ctx) || (need_nonzero && !self.is_nonzero_literal(child))
            {
                return false;
            }
            need_nonzero = false;
        }
        saw_operand
    }

    fn is_nonzero_literal(&self, mut node: &Cst) -> bool {
        loop {
            match node.rule {
                Syntax::Number => {
                    return matches!(
                        self.source.tokens.get(node.start).map(|t| t.kind),
                        Some(Kind::Number(v)) if v != 0
                    );
                }
                Syntax::Cast if children(node, Syntax::CastType).next().is_some() => return false,
                Syntax::Unary if children(node, Syntax::PrefixOperator).next().is_some() => {
                    return false;
                }
                Syntax::Primary
                    if node
                        .kids
                        .iter()
                        .any(|k| k.rule == Syntax::ConstPostfixSuffix) =>
                {
                    return false;
                }
                Syntax::Expression
                | Syntax::Conjunction
                | Syntax::Comparison
                | Syntax::BitOr
                | Syntax::BitXor
                | Syntax::BitAnd
                | Syntax::Shift
                | Syntax::Sum
                | Syntax::Product
                | Syntax::Cast
                | Syntax::Unary
                | Syntax::Primary => {
                    let mut sub = node.kids.iter().filter(|k| k.rule.terminal().is_none());
                    let Some(first) = sub.next() else {
                        return false;
                    };
                    if sub.next().is_some() {
                        return false;
                    }
                    node = first;
                }
                _ => return false,
            }
        }
    }

    fn is_const_place(&self, place: &Cst, ctx: &Context) -> bool {
        let path = self.place_path(place);
        let Some(root) = path.first() else {
            return false;
        };
        if path.len() == 1 {
            if self.source.modern && matches!(root.as_str(), "true" | "false") {
                return true;
            }
            if ctx.runtime_bindings.contains(root) {
                return false;
            }
            return ctx.const_params.contains(root)
                || matches!(self.const_kind(root, ctx), Some(ConstKind::Scalar));
        }
        matches!(self.const_kind(root, ctx), Some(ConstKind::Record))
    }

    fn const_kind(&self, raw: &str, ctx: &Context) -> Option<ConstKind> {
        self.lookup_const(raw, ctx).map(classify_const)
    }

    fn lookup_const(&self, raw: &str, ctx: &Context) -> Option<&str> {
        if ctx.runtime_bindings.contains(raw) {
            return None;
        }
        if let Some(rest) = raw.strip_prefix("Self::") {
            let ty = ctx.impl_type.as_deref()?;
            return self
                .consts
                .get(&format!("{ty}::{rest}"))
                .map(String::as_str);
        }
        if let Some(val) = self.consts.get(raw) {
            return Some(val.as_str());
        }
        if let Some((owner, rest)) = raw.rsplit_once("::") {
            let resolved = self.resolve_alias(owner);
            if resolved != owner {
                return self
                    .consts
                    .get(&format!("{resolved}::{rest}"))
                    .map(String::as_str);
            }
        }
        None
    }
}

fn classify_const(val: &str) -> ConstKind {
    if val.is_empty() || val == "..." || val.starts_with("[...") {
        return ConstKind::Unknown;
    }
    if is_scalar_display(val) {
        return ConstKind::Scalar;
    }
    if let Some(inner) = val.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let mut depth = 1usize;
        let mut rest = inner;
        while let Some(next) = rest.strip_prefix('[') {
            depth += 1;
            rest = next;
        }
        if rest.starts_with("...") {
            return ConstKind::Unknown;
        }
        let first = rest.split([',', ']']).next().unwrap_or("").trim();
        if first.is_empty() || is_scalar_display(first) {
            return if depth == 1 {
                ConstKind::Array1d
            } else {
                ConstKind::ArrayMulti
            };
        }
        return ConstKind::RecordArray;
    }
    if val.starts_with('(') || val.contains('{') || val.contains("::") {
        return ConstKind::Record;
    }
    ConstKind::Unknown
}

fn is_scalar_display(s: &str) -> bool {
    if matches!(s, "true" | "false") {
        return true;
    }
    let digits = s.strip_prefix('-').unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}
