//! Compile-time `const` expressions (issue #1054; spec/lang/README.md,
//! Derived forms): `const NAME = e` folds `e` to one 32-bit word when the
//! program is read. `e` is built from numbers, earlier `const` words,
//! parentheses and every expression operator, each with the meaning
//! core.bend's `eval` gives it on words (modulo 2^32; `!`, the comparisons,
//! `&&` and `||` give 0 or 1; a shift by `k` ≥ 32 gives 0, `>>$` by `k` ≥ 31
//! the sign fill); a derived operator folds to the value of its core form.
//! Any other name, a struct field `s.f`, `old(x)`, `m[e]` or `a[e]` is
//! `R-WF-017` (`invalid-const`).
//!
//! The expression is read before the declarations are resolved
//! ([`crate::structs::build_decls`] folds it in declaration order), so a
//! name stays a name until then.

use recant_ast::ast::{BinOp, Name};

use crate::derived_ops::Derived;
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::read::{Reader, kids, leaf, too_deep};
use crate::structs::StructLayout;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConstValue {
    Record(String, Arc<[(String, ConstValue)]>),
    RecordArray(Arc<[ConstValue]>),
    SymbolicArray(Arc<ConstValue>, Option<String>),
    Integer(i128),
    Word(u32),
    Wide(u64),
    Bytes(Arc<[u8]>),
    Scalar(crate::types::ScalarType, u64),
    Array(crate::types::ScalarType, Arc<[u64]>, Vec<u32>),
    Tag(String, u32),
}

impl ConstValue {
    pub(crate) fn word(&self) -> Option<u32> {
        match self {
            Self::Word(value) | Self::Tag(_, value) => Some(*value),
            Self::Scalar(ty, value) if !ty.is_wide() => Some(*value as u32),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConstArg {
    pub(crate) expr: ConstExpr,
    pub(crate) bare_underscore: bool,
}

impl ConstArg {
    pub(crate) fn is_hole(&self, layout: &StructLayout, has_local: impl Fn(&str) -> bool) -> bool {
        self.bare_underscore
            && !has_local("_")
            && !crate::const_fn_generics::layout_binds_underscore(layout)
    }
}

/// A `const` expression as written, its operators by their productions.
#[derive(Clone, Debug)]
pub(crate) enum ConstExpr {
    Branch(Box<crate::const_value_expr::Branch>),
    Record(Option<Name>, Vec<(Name, Self)>, Option<Box<Self>>, Span),
    Field(Box<Self>, Name),
    Call(Name, Option<Vec<ConstArg>>, Vec<Self>),
    Comprehension(Box<crate::const_fn_iter::Iteration>, Box<Self>),
    /// A number.
    Lit(ConstValue),
    Boolean(Name, bool),
    Cast(crate::types::ScalarType, Box<Self>, Span),
    Typed(crate::type_alias::Alias, Box<Self>, Span),
    Array(Vec<Self>, Option<Box<Self>>, Span),
    ByteIndex(Box<Self>, Box<Self>, Span),
    ByteLength(Box<Self>, Span),
    ArrayLength(Vec<Name>, Vec<ConstExpr>, Span),
    Variant(Name, Name),
    /// A name, which must be an earlier `const`.
    Name(Name),
    /// A form that is no constant, and what it is.
    NotConst(Span, String),
    /// A prefix operator: `!`, `~` or `-`.
    Unary(Rule, Span, Box<ConstExpr>),
    /// A binary operator of two words.
    Bin(Rule, Span, Box<ConstExpr>, Box<ConstExpr>),
}

/// The production of an operator node, if `n` is one.
fn op_rule(n: &Cst) -> Option<Rule> {
    let r = leaf(n).rule;
    let known = crate::read_ops::from_rule::<BinOp>(r).is_some()
        || Derived::from_rule(r).is_some()
        || matches!(r, Rule::Not | Rule::Complement);
    known.then_some(r)
}

fn bit(b: bool) -> u32 {
    u32::from(b)
}

/// The word of the prefix operator `op` on `a`.
fn unary(op: Rule, a: u32) -> Option<u32> {
    Some(match op {
        Rule::Not => bit(a == 0),
        Rule::Complement => !a,
        Rule::Minus => a.wrapping_neg(),
        _ => return None,
    })
}

/// The word of the binary operator `op` on `a` and `b`.
fn binary(op: Rule, a: u32, b: u32) -> Option<u32> {
    if let Some(op) = crate::read_ops::from_rule::<BinOp>(op) {
        return op.word(a, b);
    }
    let (sa, sb) = (a as i32, b as i32);
    Some(match op {
        Rule::NotEqual => bit(a != b),
        Rule::Less => bit(a < b),
        Rule::LessEqual => bit(a <= b),
        Rule::Greater => bit(a > b),
        Rule::GreaterEqual => bit(a >= b),
        Rule::SignedLess => bit(sa < sb),
        Rule::SignedLessEqual => bit(sa <= sb),
        Rule::SignedGreater => bit(sa > sb),
        Rule::SignedGreaterEqual => bit(sa >= sb),
        Rule::LogicalOr => bit(a != 0 || b != 0),
        Rule::LogicalAnd => bit(a != 0 && b != 0),
        _ => return None,
    })
}

impl ConstExpr {
    /// The word of the expression against the `const`s declared so far,
    /// or `None` with every name and form that is no constant diagnosed
    /// (a name whose own `const` failed, in `bad`, is not diagnosed again).
    pub(crate) fn eval(
        &self,
        layout: &StructLayout,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<ConstValue> {
        if self.needs_evaluator()
            || matches!(self, Self::Typed(alias, _, _) if crate::const_records::contains_record(alias, layout))
            || matches!(self, Self::Typed(alias, value, _) if crate::const_arrays::structural_array(alias, value, layout))
        {
            return crate::const_fn::evaluate(self, layout, errors);
        }
        self.eval_legacy(layout, errors)
    }

    pub(crate) fn eval_legacy(
        &self,
        layout: &StructLayout,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<ConstValue> {
        match self {
            Self::Branch(..) | Self::Record(..) | Self::Field(..) => {
                crate::const_fn::evaluate(self, layout, errors)
            }
            Self::Call(name, ..) => invalid(errors, name.span, "not a declared const fn".into()),
            Self::Comprehension(..) => crate::const_fn::evaluate(self, layout, errors),
            Self::Lit(v) => Some(v.clone()),
            Self::Boolean(name, value) => Some(
                layout
                    .consts
                    .get(&name.text)
                    .cloned()
                    .unwrap_or(ConstValue::Word(u32::from(*value))),
            ),
            Self::Cast(ty, value, span) => {
                crate::const_casts::evaluate(*ty, value, *span, layout, errors)
            }
            Self::Typed(ty, value, span) => {
                crate::const_arrays::evaluate(ty, value, *span, layout, errors)
            }
            Self::Array(_, _, span) => invalid(
                errors,
                *span,
                "an array literal requires an array type".into(),
            ),
            Self::Variant(ty, variant)
                if layout.consts.contains_key(&format!(
                    "{}::{}",
                    ty.text.trim_start_matches("enum "),
                    variant.text
                )) =>
            {
                layout
                    .consts
                    .get(&format!(
                        "{}::{}",
                        ty.text.trim_start_matches("enum "),
                        variant.text
                    ))
                    .cloned()
            }
            Self::Variant(ty, variant) => crate::enums::tag(layout, ty, variant)
                .map(ConstValue::Word)
                .or_else(|| {
                    errors.push(crate::enums::unknown_variant(ty, variant));
                    None
                }),
            Self::Name(name) => {
                if let Some(value) = layout.consts.get(&name.text) {
                    return Some(value.clone());
                }
                if !layout.bad_consts.contains(&name.text) {
                    errors.push(Diagnostic::new(
                        Code::InvalidConst,
                        name.span,
                        format!("`{}` is not a declared const", name.text),
                    ));
                }
                None
            }
            Self::NotConst(span, what) => invalid(
                errors,
                *span,
                format!(
                    "{what}, not a constant: a const expression reads only literals, earlier consts and operators"
                ),
            ),
            Self::ByteIndex(bytes, index, span) => {
                if let Self::Name(name) = bytes.as_ref()
                    && !layout.consts.contains_key(&name.text)
                    && !layout.bad_consts.contains(&name.text)
                {
                    return invalid(
                        errors,
                        *span,
                        "`a[e]` reads an array element, not a constant".into(),
                    );
                }
                let bytes = bytes.eval(layout, errors)?;
                let index = index.eval(layout, errors)?.word();
                if let ConstValue::RecordArray(values) = &bytes {
                    return index
                        .and_then(|i| values.get(i as usize))
                        .cloned()
                        .or_else(|| {
                            invalid(errors, *span, "constant array index out of bounds".into())
                        });
                }
                if let ConstValue::Array(ty, values, dims) = &bytes {
                    if let Some(i) = index.filter(|i| *i < dims[0]) {
                        let stride = values.len() / dims[0] as usize;
                        let start = i as usize * stride;
                        return Some(if dims.len() == 1 {
                            ConstValue::Scalar(*ty, values[start])
                        } else {
                            ConstValue::Array(
                                *ty,
                                values[start..start + stride].into(),
                                dims[1..].to_vec(),
                            )
                        });
                    }
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        *span,
                        "constant array index is out of bounds",
                    ));
                    return None;
                }
                if let (ConstValue::Bytes(bytes), Some(index)) = (bytes, index)
                    && let Some(byte) = bytes.get(index as usize)
                {
                    return Some(ConstValue::Word(u32::from(*byte)));
                }
                invalid(
                    errors,
                    *span,
                    "expected an in-bounds constant byte index".into(),
                )
            }
            Self::ArrayLength(path, indices, span) => {
                for (depth, index) in indices.iter().enumerate() {
                    let len =
                        crate::array_len::evaluate(layout, path, depth, *span, errors)?.word()?;
                    if index.eval(layout, errors)?.word().is_none_or(|i| i >= len) {
                        errors.push(Diagnostic::new(
                            Code::ArraySize,
                            *span,
                            "array index in len is out of bounds",
                        ));
                        return None;
                    }
                }
                crate::array_len::evaluate(layout, path, indices.len(), *span, errors)
            }
            Self::ByteLength(bytes, span) => {
                if let ConstValue::Bytes(bytes) = bytes.eval(layout, errors)?
                    && let Ok(len) = u32::try_from(bytes.len())
                {
                    return Some(ConstValue::Word(len));
                }
                invalid(errors, *span, "len requires a byte string".into())
            }
            Self::Unary(op, span, a) => {
                (match crate::const_arrays::numeric(a.eval(layout, errors)?) {
                    ConstValue::Word(a) => unary(*op, a).map(ConstValue::Word),
                    ConstValue::Wide(a) => match op {
                        Rule::Not => Some(ConstValue::Word(bit(a == 0))),
                        Rule::Complement => Some(ConstValue::Wide(!a)),
                        Rule::Minus => Some(ConstValue::Wide(a.wrapping_neg())),
                        _ => None,
                    },
                    ConstValue::SymbolicArray(..)
                    | ConstValue::Record(..)
                    | ConstValue::RecordArray(..)
                    | ConstValue::Integer(_)
                    | ConstValue::Bytes(_)
                    | ConstValue::Array(..)
                    | ConstValue::Tag(..)
                    | ConstValue::Scalar(..) => None,
                })
                .or_else(|| invalid(errors, *span, "invalid constant operand".into()))
            }
            Self::Bin(op, span, a, b) => {
                let (a, b) = (a.eval(layout, errors), b.eval(layout, errors));
                let composite = |v: &Option<ConstValue>| {
                    matches!(
                        v,
                        Some(
                            ConstValue::Record(..)
                                | ConstValue::RecordArray(_)
                                | ConstValue::Array(..)
                                | ConstValue::Bytes(_)
                        )
                    )
                };
                if composite(&a) || composite(&b) {
                    return crate::const_fn::evaluate(self, layout, errors);
                }
                let value = match (
                    crate::const_arrays::numeric(a?),
                    crate::const_arrays::numeric(b?),
                ) {
                    (ConstValue::Word(a), ConstValue::Word(b)) => {
                        binary(*op, a, b).map(ConstValue::Word)
                    }
                    (ConstValue::Wide(a), ConstValue::Word(b)) => wide_binary(*op, a, u64::from(b)),
                    (ConstValue::Word(a), ConstValue::Wide(b)) => wide_binary(*op, u64::from(a), b),
                    (ConstValue::Wide(a), ConstValue::Wide(b)) => wide_binary(*op, a, b),
                    _ => None,
                };
                value.or_else(|| {
                    invalid(
                        errors,
                        *span,
                        format!(
                            "invalid constant operands to '{}'",
                            op.terminal().unwrap_or_default()
                        ),
                    )
                })
            }
        }
    }
}

fn invalid(errors: &mut Vec<Diagnostic>, span: Span, message: String) -> Option<ConstValue> {
    errors.push(Diagnostic::new(Code::InvalidConst, span, message));
    None
}

pub(crate) fn wide_binary(op: Rule, a: u64, b: u64) -> Option<ConstValue> {
    let (sa, sb) = (a as i64, b as i64);
    let shift = u32::try_from(b).unwrap_or(u32::MAX);
    let predicate = match op {
        Rule::Equal => a == b,
        Rule::NotEqual => a != b,
        Rule::Less => a < b,
        Rule::LessEqual => a <= b,
        Rule::Greater => a > b,
        Rule::GreaterEqual => a >= b,
        Rule::SignedLess => sa < sb,
        Rule::SignedLessEqual => sa <= sb,
        Rule::SignedGreater => sa > sb,
        Rule::SignedGreaterEqual => sa >= sb,
        Rule::LogicalOr => a != 0 || b != 0,
        Rule::LogicalAnd => a != 0 && b != 0,
        _ => {
            return Some(ConstValue::Wide(match op {
                Rule::Plus => a.wrapping_add(b),
                Rule::Minus => a.wrapping_sub(b),
                Rule::Times => a.wrapping_mul(b),
                Rule::And => a & b,
                Rule::Or => a | b,
                Rule::Xor => a ^ b,
                Rule::ShiftLeft => a.checked_shl(shift).unwrap_or(0),
                Rule::ShiftRight => a.checked_shr(shift).unwrap_or(0),
                Rule::ArithmeticShiftRight => (sa >> shift.min(63)) as u64,
                _ => return None,
            }));
        }
    };
    Some(ConstValue::Word(bit(predicate)))
}

impl Reader<'_> {
    /// The `const` expression of the expression production `n`.
    pub(crate) fn const_expr(&self, n: &Cst) -> Result<ConstExpr, Diagnostic> {
        self.const_depth(n).map(|(e, _)| e)
    }

    /// The `const` expression of `n` and the depth of its tree (a long
    /// flat chain is refused at [`MAX_DEPTH`], as in [`Reader::expr`]).
    pub(crate) fn const_depth(&self, n: &Cst) -> Result<(ConstExpr, usize), Diagnostic> {
        if matches!(n.rule, Rule::Cast | Rule::ConstCast) && !kids(n, Rule::CastType).is_empty() {
            return self.const_cast(n);
        }
        let not_const = |what: String| Ok((ConstExpr::NotConst(self.span(n), what), 1));
        match n.rule {
            Rule::ConstIfExpression | Rule::ConstMatchExpression => {
                return Ok((self.const_branch(n)?, 1));
            }
            Rule::ConstArrayLiteral | Rule::ConstRecordLiteral | Rule::ConstTupleLiteral => {
                return Ok((self.const_value_expr(n)?, 1));
            }
            Rule::ConstCall => return Ok((self.const_call(n)?, 1)),
            Rule::Primary | Rule::ConstAtom if crate::const_postfix::is_postfix(n) => {
                return self.const_postfix(n);
            }
            Rule::ScalarLimit => return Ok((self.scalar_limit(n)?, 1)),
            Rule::Number | Rule::CharacterLiteral => {
                return Ok((ConstExpr::Lit(self.number_value(n)?), 1));
            }
            Rule::ByteStringLiteral => {
                return Ok((
                    ConstExpr::Lit(ConstValue::Bytes(self.byte_string(n)?.into())),
                    1,
                ));
            }
            Rule::ByteLiteralRead | Rule::ByteLength => {
                return Ok((self.byte_expr(n)?, 1));
            }
            Rule::VariantTag => {
                let (ty, variant) = self.variant_tag(n)?;
                return Ok((ConstExpr::Variant(ty, variant), 1));
            }
            Rule::Identifier => return Ok((self.const_name(self.name(n)?), 1)),
            Rule::Place => return Ok((self.const_path(n)?, 1)),
            Rule::OldValue => return not_const("`old` reads an entry state".into()),
            Rule::MemoryRead => return not_const("`m[e]` reads the data memory".into()),
            Rule::ArrayRead => {
                let [el] = kids(n, Rule::ArrayElement)[..] else {
                    return Err(self.odd(n));
                };
                return Ok((self.const_index_expr(el)?, 1));
            }
            Rule::DeclassifyValue => {
                return not_const("`declassify` releases a secret when the program runs".into());
            }
            _ => {}
        }
        let parts: Vec<&Cst> = (n.kids.iter())
            .filter(|k| op_rule(k).is_some() || k.rule.terminal().is_none())
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        if let (Some(op), [a]) = (op_rule(first), rest) {
            let (a, d) = self.const_depth(a)?;
            return Ok((ConstExpr::Unary(op, self.span(first), Box::new(a)), d + 1));
        }
        let (mut acc, mut depth) = self.const_depth(first)?;
        for pair in rest.chunks(2) {
            let ([o, rhs], Some(op)) = (pair, pair.first().and_then(|o| op_rule(o))) else {
                return Err(self.odd(n));
            };
            let (r, d) = self.const_depth(rhs)?;
            depth = depth.max(d);
            acc = ConstExpr::Bin(op, self.span(o), Box::new(acc), Box::new(r));
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(o), false));
            }
        }
        Ok((acc, depth))
    }
}
