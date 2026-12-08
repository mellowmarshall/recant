use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::{ExprType, Locals, value_type};
use crate::const_record_types::{Shape, named};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub(crate) enum Pattern {
    Discard(Span),
    Binding(Name, bool),
    Tuple(Vec<Self>, Span),
    Array(Vec<Self>, Span),
    Struct(Name, Vec<(Name, Self)>, bool),
}

impl Reader<'_> {
    pub(crate) fn const_pattern(&self, node: &Cst) -> Result<Pattern, Diagnostic> {
        match node.rule {
            Rule::ConstBindingPattern => self.const_pattern(&node.kids[0]),
            Rule::ConstNamePattern => {
                let name = self.name(kids(node, Rule::Identifier)[0])?;
                let mutable = !kids(node, Rule::MutableQualifier).is_empty();
                if name.text == "_" {
                    if mutable {
                        return Err(invalid(name.span, "wildcard cannot be mutable"));
                    }
                    Ok(Pattern::Discard(name.span))
                } else {
                    Ok(Pattern::Binding(name, mutable))
                }
            }
            Rule::ConstTuplePattern => Ok(Pattern::Tuple(
                kids(node, Rule::ConstBindingPattern)
                    .into_iter()
                    .map(|n| self.const_pattern(n))
                    .collect::<Result<_, _>>()?,
                self.span(node),
            )),
            Rule::ConstArrayPattern => Ok(Pattern::Array(
                kids(node, Rule::ConstBindingPattern)
                    .into_iter()
                    .map(|n| self.const_pattern(n))
                    .collect::<Result<_, _>>()?,
                self.span(node),
            )),
            Rule::ConstStructPattern => {
                let name = self.name(kids(node, Rule::Identifier)[0])?;
                let fields = kids(node, Rule::ConstFieldPattern)
                    .into_iter()
                    .map(|field| {
                        if let Some(pattern) = kids(field, Rule::ConstBindingPattern).first() {
                            Ok((
                                self.name(kids(field, Rule::Identifier)[0])?,
                                self.const_pattern(pattern)?,
                            ))
                        } else {
                            let pattern = kids(field, Rule::ConstNamePattern)[0];
                            Ok((
                                self.name(kids(pattern, Rule::Identifier)[0])?,
                                self.const_pattern(pattern)?,
                            ))
                        }
                    })
                    .collect::<Result<_, Diagnostic>>()?;
                Ok(Pattern::Struct(
                    name,
                    fields,
                    !kids(node, Rule::ExclusiveRange).is_empty(),
                ))
            }
            _ => Err(self.odd(node)),
        }
    }
}

impl Pattern {
    pub(crate) fn span(&self) -> Span {
        match self {
            Self::Discard(span) | Self::Tuple(_, span) | Self::Array(_, span) => *span,
            Self::Binding(name, _) | Self::Struct(name, ..) => name.span,
        }
    }

    pub(crate) fn mutable(&self) -> Option<Span> {
        match self {
            Self::Binding(name, mutable) => mutable.then_some(name.span),
            Self::Tuple(patterns, _) | Self::Array(patterns, _) => {
                patterns.iter().find_map(Self::mutable)
            }
            Self::Struct(_, fields, _) => fields.iter().find_map(|(_, p)| p.mutable()),
            Self::Discard(_) => None,
        }
    }

    pub(crate) fn binds(&self, text: &str) -> bool {
        match self {
            Self::Binding(name, _) => name.text == text,
            Self::Tuple(patterns, _) | Self::Array(patterns, _) => {
                patterns.iter().any(|p| p.binds(text))
            }
            Self::Struct(_, fields, _) => fields.iter().any(|(_, p)| p.binds(text)),
            Self::Discard(_) => false,
        }
    }

    pub(crate) fn names(
        &self,
        visit: &mut impl FnMut(&Name) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        match self {
            Self::Binding(name, _) => visit(name)?,
            Self::Tuple(patterns, _) | Self::Array(patterns, _) => {
                for pattern in patterns {
                    pattern.names(visit)?;
                }
            }
            Self::Struct(_, fields, _) => {
                for (_, pattern) in fields {
                    pattern.names(visit)?;
                }
            }
            Self::Discard(_) => {}
        }
        Ok(())
    }

    fn open(&self, locals: &mut Locals) {
        match self {
            Self::Binding(name, mutable) => {
                locals.insert(name.text.clone(), (ExprType::Unknown, *mutable));
            }
            Self::Tuple(patterns, _) | Self::Array(patterns, _) => {
                patterns.iter().for_each(|p| p.open(locals));
            }
            Self::Struct(_, fields, _) => fields.iter().for_each(|(_, p)| p.open(locals)),
            Self::Discard(_) => {}
        }
    }

    pub(crate) fn check(
        &self,
        ty: ExprType,
        layout: &StructLayout,
        locals: &mut Locals,
    ) -> Result<(), Diagnostic> {
        if let Self::Binding(name, mutable) = self {
            locals.insert(name.text.clone(), (ty, *mutable));
            return Ok(());
        }
        if matches!(self, Self::Discard(_)) {
            return Ok(());
        }
        if ty == ExprType::Unknown {
            self.open(locals);
            return Ok(());
        }
        let ExprType::Aggregate(value) = ty else {
            return Err(invalid(
                self.span(),
                if matches!(self, Self::Array(..)) {
                    "array pattern requires an array"
                } else {
                    "destructuring requires a tuple or struct"
                },
            ));
        };
        self.values(&value, layout, &mut |name, mutable, value| {
            locals.insert(name.text.clone(), (value_type(&value), mutable));
            Ok(())
        })
    }

    pub(crate) fn values(
        &self,
        value: &ConstValue,
        layout: &StructLayout,
        bind: &mut impl FnMut(&Name, bool, ConstValue) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        match self {
            Self::Discard(_) => Ok(()),
            Self::Binding(name, mutable) => bind(name, *mutable, value.clone()),
            Self::Tuple(patterns, span) => {
                let ConstValue::Record(key, fields) = value else {
                    return Err(invalid(*span, "tuple pattern requires a tuple"));
                };
                if !(key.is_empty() || key.starts_with('(')) || fields.len() != patterns.len() {
                    return Err(invalid(*span, "tuple pattern type or arity mismatch"));
                }
                for (index, pattern) in patterns.iter().enumerate() {
                    let field = fields
                        .iter()
                        .find(|(name, _)| name == &index.to_string())
                        .ok_or_else(|| invalid(*span, "tuple pattern requires a tuple"))?;
                    pattern.values(&field.1, layout, bind)?;
                }
                Ok(())
            }
            Self::Array(patterns, span) => {
                if let ConstValue::SymbolicArray(element, _) = value {
                    return patterns
                        .iter()
                        .try_for_each(|pattern| pattern.values(element, layout, bind));
                }
                let length = match value {
                    ConstValue::RecordArray(values) => values.len(),
                    ConstValue::Array(_, _, dims) => dims[0] as usize,
                    _ => return Err(invalid(*span, "array pattern requires an array")),
                };
                if length != patterns.len() {
                    return Err(invalid(
                        *span,
                        format!(
                            "array pattern binds {} elements but the array has {length}",
                            patterns.len()
                        ),
                    ));
                }
                let values = crate::const_record_reads::elements(value, *span)?;
                for (pattern, value) in patterns.iter().zip(&values) {
                    pattern.values(value, layout, bind)?;
                }
                Ok(())
            }
            Self::Struct(owner, patterns, rest) => {
                let Shape::Record(expected, _) = named(&owner.text, layout, owner.span, 0)? else {
                    return Err(invalid(owner.span, "struct pattern requires a struct type"));
                };
                let ConstValue::Record(actual, fields) = value else {
                    return Err(invalid(owner.span, "struct pattern requires a struct"));
                };
                if &expected != actual || expected.starts_with('(') {
                    return Err(invalid(owner.span, "struct pattern type mismatch"));
                }
                if crate::const_enum_types::is_enum(&expected) {
                    return Err(crate::const_enum_types::not_a_struct(&expected, owner.span));
                }
                let mut seen = HashSet::new();
                for (name, pattern) in patterns {
                    if !seen.insert(&name.text) {
                        return Err(invalid(name.span, "duplicate struct pattern field"));
                    }
                    let field = fields
                        .iter()
                        .find(|(field, _)| field == &name.text)
                        .ok_or_else(|| invalid(name.span, "unknown struct pattern field"))?;
                    pattern.values(&field.1, layout, bind)?;
                }
                if !rest && seen.len() != fields.len() {
                    return Err(invalid(
                        owner.span,
                        "missing struct pattern field; use .. to discard",
                    ));
                }
                Ok(())
            }
        }
    }
}
