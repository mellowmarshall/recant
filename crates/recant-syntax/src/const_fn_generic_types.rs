use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn::invalid;
use crate::const_record_types::Shape;
use crate::grammar::Rule;
use crate::read::Reader;
use crate::structs::StructLayout;
use crate::type_alias::AliasKind;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Length {
    Known(u32),
    Symbolic(String),
    Deferred,
}

pub(crate) fn symbolic(expr: &ConstExpr, layout: &StructLayout) -> Option<Option<String>> {
    fn spelling(expr: &ConstExpr, layout: &StructLayout) -> Option<(Option<String>, bool)> {
        match expr {
            ConstExpr::Name(n) => match layout.generic_consts.get(&n.text) {
                Some(Length::Symbolic(s)) => Some((Some(s.clone()), true)),
                Some(Length::Deferred) => Some((None, true)),
                Some(Length::Known(n)) => Some((Some(n.to_string()), false)),
                None => layout
                    .consts
                    .get(&n.text)?
                    .word()
                    .map(|n| (Some(n.to_string()), false)),
            },
            ConstExpr::Lit(v) => Some((
                Some(
                    crate::const_fn_scalar::integer(v, Span::default())
                        .ok()?
                        .to_string(),
                ),
                false,
            )),
            ConstExpr::Bin(op, _, a, b) => {
                let (a, sa) = spelling(a, layout)?;
                let (b, sb) = spelling(b, layout)?;
                let terminal = op.terminal()?;
                Some((
                    a.zip(b).map(|(a, b)| format!("({a}{terminal}{b})")),
                    sa || sb,
                ))
            }
            ConstExpr::Unary(op, _, v) => {
                let (v, s) = spelling(v, layout)?;
                let terminal = op.terminal()?;
                Some((v.map(|v| format!("({terminal}{v})")), s))
            }
            _ => None,
        }
    }
    spelling(expr, layout).and_then(|(s, symbolic)| symbolic.then_some(s))
}

pub(crate) fn alias(text: &str, span: Span) -> Result<crate::type_alias::Alias, Diagnostic> {
    let prefixed = format!("edition \"2027\" {text}");
    let mut lexed = crate::lexer::lex(&prefixed);
    lexed.tokens = crate::ed2027_angles::split_angles(&prefixed, lexed.tokens);
    for token in &mut lexed.tokens {
        token.span = span;
    }
    let stream = crate::parse::Tokens {
        toks: &lexed.tokens,
        source: None,
    };
    let tree = crate::engine::run(&stream, Rule::ModernType, 2)
        .map_err(|_| invalid(span, "invalid const fn type"))?;
    Reader::new(&lexed.tokens).const_type(&crate::ed2027_lower::normalize(tree, &lexed.tokens))
}

pub(crate) fn tuple_fields(name: &str) -> Vec<&str> {
    let mut depth = 0usize;
    name[1..name.len() - 1]
        .split(|c| {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
            c == ',' && depth == 0
        })
        .collect()
}

pub(crate) fn tuple_shape(
    name: &str,
    layout: &StructLayout,
    span: Span,
    depth: usize,
) -> Result<Shape, Diagnostic> {
    let fields = tuple_fields(name)
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let alias = alias(text, span)?;
            if alias.secret {
                return Err(invalid(span, "secret constant types are unsupported"));
            }
            Ok((
                i.to_string(),
                crate::const_record_types::shape(&alias.kind, layout, span, depth + 1)?,
            ))
        })
        .collect::<Result<Vec<_>, Diagnostic>>()?;
    let key = format!(
        "({})",
        fields
            .iter()
            .map(|(_, s)| shape_name(s))
            .collect::<Vec<_>>()
            .join(",")
    );
    Ok(Shape::Record(key, fields))
}

fn shape_name(shape: &Shape) -> String {
    match shape {
        Shape::Scalar(ty) => ty.name().into(),
        Shape::Record(name, _) => name.clone(),
        Shape::Array(element, n) => format!("[{};{n}]", shape_name(element)),
        Shape::SymbolicArray(element, Some(n)) => format!("[{};{n}]", shape_name(element)),
        Shape::SymbolicArray(element, None) => format!("[{};?]", shape_name(element)),
    }
}

pub(crate) fn dimension(
    length: &crate::const_word::Syntax,
    span: Span,
) -> Result<ConstExpr, Diagnostic> {
    let mut tokens = Vec::new();
    let tree = length.insert(&mut tokens, span);
    Reader::new(&tokens).const_expr(&tree)
}

#[derive(Clone, Copy)]
pub(crate) struct Inference<'a> {
    pub(crate) params: &'a [recant_ast::ast::Name],
    pub(crate) partial: bool,
}

pub(crate) fn infer(
    kind: &AliasKind,
    actual: &ConstValue,
    mode: Inference<'_>,
    bound: &mut std::collections::HashMap<String, Length>,
    layout: &StructLayout,
    span: Span,
    depth: usize,
) -> Result<(), Diagnostic> {
    if depth > 32 {
        return Err(invalid(span, "constant type nesting exceeds 32"));
    }
    match kind {
        AliasKind::Array(element, length) => {
            if mode.partial && matches!(actual, ConstValue::Bytes(_)) {
                return Ok(());
            }
            let (len, value) = match actual {
                ConstValue::SymbolicArray(element, Some(n)) => {
                    (Length::Symbolic(n.clone()), (**element).clone())
                }
                ConstValue::SymbolicArray(element, None) => (Length::Deferred, (**element).clone()),
                _ => {
                    let values = crate::const_record_reads::elements(actual, span)?;
                    let value = values
                        .first()
                        .ok_or_else(|| invalid(span, "empty constant array"))?
                        .clone();
                    (Length::Known(values.len() as u32), value)
                }
            };
            if let ConstExpr::Name(name) = dimension(length, span)?
                && mode.params.iter().any(|p| p.text == name.text)
            {
                match bound.get(&name.text) {
                    None => {
                        bound.insert(name.text, len);
                    }
                    Some(Length::Deferred) if len != Length::Deferred => {
                        bound.insert(name.text, len);
                    }
                    Some(previous) if *previous != len && len != Length::Deferred => {
                        return Err(invalid(span, "conflicting inferred const fn array lengths"));
                    }
                    _ => {}
                }
            }
            infer(element, &value, mode, bound, layout, span, depth + 1)?;
        }
        AliasKind::Named(name, _) if name.starts_with('(') => {
            let ConstValue::Record(_, values) = actual else {
                return Err(invalid(span, "expected constant tuple"));
            };
            let fields = tuple_fields(name);
            if fields.len() != values.len() {
                return Err(invalid(span, "constant tuple arity mismatch"));
            }
            for (i, text) in fields.into_iter().enumerate() {
                let value = values
                    .iter()
                    .find(|(n, _)| *n == i.to_string())
                    .ok_or_else(|| invalid(span, "missing tuple field"))?;
                infer(
                    &alias(text, span)?.kind,
                    &value.1,
                    mode,
                    bound,
                    layout,
                    span,
                    depth + 1,
                )?;
            }
        }
        AliasKind::Named(name, _) => {
            if let Some(alias) = layout.aliases.get(name) {
                infer(&alias.kind, actual, mode, bound, layout, span, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}
