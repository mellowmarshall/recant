use crate::const_expr::ConstExpr;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

pub(crate) fn validate(
    block: &Cst,
    tokens: &[Token],
    params: &[Name],
    layout: &StructLayout,
) -> Result<(), Diagnostic> {
    let reader = Reader::new(tokens);
    let owner = reader.name(kids(block, Rule::Identifier)[0])?.text;
    let constants = kids(block, Rule::ConstDeclaration)
        .into_iter()
        .map(|n| {
            Ok((
                reader.name(kids(n, Rule::Identifier)[0])?.text,
                reader.const_initializer(n)?,
            ))
        })
        .collect::<Result<HashMap<_, _>, Diagnostic>>()?;
    let mut check = Check {
        owner: &owner,
        constants: &constants,
        params,
        layout: layout.clone(),
        active: HashSet::new(),
        done: HashMap::new(),
    };
    for name in constants.keys() {
        check.constant(name, reader.span(block))?;
    }
    Ok(())
}

struct Check<'a> {
    owner: &'a str,
    constants: &'a HashMap<String, ConstExpr>,
    params: &'a [Name],
    layout: StructLayout,
    active: HashSet<String>,
    done: HashMap<String, bool>,
}

impl Check<'_> {
    fn constant(&mut self, name: &str, span: recant_ast::span::Span) -> Result<bool, Diagnostic> {
        if let Some(dynamic) = self.done.get(name) {
            return Ok(*dynamic);
        }
        if !self.active.insert(name.to_owned()) {
            return Err(Diagnostic::new(
                Code::InvalidConst,
                span,
                "cyclic associated constant",
            ));
        }
        let Some(expr) = self.constants.get(name) else {
            return Err(Diagnostic::new(
                Code::InvalidConst,
                span,
                format!("unknown associated constant {name}"),
            ));
        };
        let dynamic = self.expr(expr)?;
        if !dynamic && let Some(value) = expr.eval(&self.layout, &mut Vec::new()) {
            self.layout
                .consts
                .insert(format!("Self::{name}"), value.clone());
            self.layout
                .consts
                .insert(format!("{}::{name}", self.owner), value);
        }
        self.active.remove(name);
        self.done.insert(name.to_owned(), dynamic);
        Ok(dynamic)
    }

    fn expr(&mut self, expr: &ConstExpr) -> Result<bool, Diagnostic> {
        let dynamic = match expr {
            ConstExpr::Field(value, _) => self.expr(value)?,
            ConstExpr::Record(_, fields, base, _) => {
                let mut dynamic = false;
                for value in fields.iter().map(|(_, e)| e).chain(base.as_deref()) {
                    dynamic |= self.expr(value)?;
                }
                dynamic
            }
            ConstExpr::Branch(..) | ConstExpr::Call(..) | ConstExpr::Comprehension(..) => {
                return self.fold(expr).map(|_| false);
            }
            ConstExpr::Lit(_) | ConstExpr::Boolean(..) => false,
            ConstExpr::Typed(ty, value, span) => {
                let mut dynamic = self.expr(value)?;
                if let crate::type_alias::AliasKind::Array(_, length) = &ty.kind {
                    let mut tokens = Vec::new();
                    let node = length.insert(&mut tokens, *span);
                    dynamic |= self.expr(&Reader::new(&tokens).const_expr(&node)?)?;
                }
                dynamic
            }
            ConstExpr::Array(values, count, _) => {
                let mut dynamic = false;
                for value in values.iter().chain(count.as_deref()) {
                    dynamic |= self.expr(value)?;
                }
                return Ok(dynamic);
            }
            ConstExpr::ArrayLength(..) => return self.fold(expr).map(|_| false),
            ConstExpr::Name(name) => {
                if self.params.iter().any(|p| p.text == name.text) {
                    true
                } else if self.layout.consts.contains_key(&name.text) {
                    false
                } else if let Some((owner, member)) = name.text.rsplit_once("::") {
                    if owner == "Self" || owner == self.owner {
                        self.constant(member, name.span)?
                    } else {
                        return self.fold(expr).map(|_| false);
                    }
                } else {
                    return self.fold(expr).map(|_| false);
                }
            }
            ConstExpr::Variant(owner, member)
                if owner.text.trim_start_matches("enum ") == "Self"
                    || owner.text.trim_start_matches("enum ") == self.owner =>
            {
                self.constant(&member.text, member.span)?
            }
            ConstExpr::Variant(_, _) => return self.fold(expr).map(|_| false),
            ConstExpr::NotConst(span, what) => {
                return Err(Diagnostic::new(
                    Code::InvalidConst,
                    *span,
                    format!("associated constant requires a constant expression: {what}"),
                ));
            }
            ConstExpr::Cast(_, value, _)
            | ConstExpr::Unary(_, _, value)
            | ConstExpr::ByteLength(value, _) => self.expr(value)?,
            ConstExpr::Bin(op, span, a, b) => {
                let left = self.expr(a)?;
                let right = self.expr(b)?;
                if !right
                    && matches!(op, Rule::Divide | Rule::Remainder)
                    && b.eval(&self.layout, &mut Vec::new()).and_then(|v| v.word()) == Some(0)
                {
                    return Err(Diagnostic::new(
                        Code::InvalidConst,
                        *span,
                        "constant division by zero",
                    ));
                }
                left || right
            }
            ConstExpr::ByteIndex(a, b, _) => self.expr(a)? | self.expr(b)?,
        };
        if !dynamic {
            self.fold(expr)?;
        }
        Ok(dynamic)
    }

    fn fold(&self, expr: &ConstExpr) -> Result<(), Diagnostic> {
        let mut errors = Vec::new();
        expr.eval(&self.layout, &mut errors);
        errors.into_iter().next().map_or(Ok(()), Err)
    }
}

pub(crate) fn templates(
    expansion: &mut crate::const_generic_types::Expansion,
) -> Result<(), crate::const_generic_types::Failure> {
    let groups = expansion.impls.values().cloned().collect::<Vec<_>>();
    for group in groups {
        for target in &group {
            let unit = target.unit;
            let values = if target.params.is_empty() {
                Some(
                    kids(
                        kids(&target.tree, Rule::TypeConstArguments)[0],
                        Rule::ConstWord,
                    )
                    .into_iter()
                    .map(|n| expansion.word(unit, n))
                    .collect::<Result<Vec<_>, _>>()?,
                )
            } else {
                None
            };
            let mut block = target.tree.clone();
            block.kids.retain(|n| n.rule != Rule::ConstDeclaration);
            let mut params = Vec::new();
            for sibling in &group {
                if sibling.params.is_empty() {
                    let found = kids(
                        kids(&sibling.tree, Rule::TypeConstArguments)[0],
                        Rule::ConstWord,
                    )
                    .into_iter()
                    .map(|n| expansion.word(sibling.unit, n))
                    .collect::<Result<Vec<_>, _>>()?;
                    if values.as_ref() != Some(&found) {
                        continue;
                    }
                }
                params.extend(sibling.params.clone());
                for constant in kids(&sibling.tree, Rule::ConstDeclaration) {
                    let mut constant = constant.clone();
                    if let Some(values) = &values {
                        let bound = sibling
                            .params
                            .iter()
                            .zip(values)
                            .map(|(p, v)| (p.text.clone(), *v))
                            .collect();
                        crate::const_generics_check::substitute(
                            &mut constant,
                            &mut expansion.units[unit].tokens,
                            &bound,
                        );
                    }
                    block.kids.push(constant);
                }
            }
            validate(
                &block,
                &expansion.units[unit].tokens,
                &params,
                &expansion.units[unit].layout,
            )
            .map_err(|d| (unit, d))?;
        }
    }
    Ok(())
}
