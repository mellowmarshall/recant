use crate::const_expr::{ConstExpr, ConstValue};
use crate::grammar::Rule;
use crate::structs::{StructLayout, TopDecl};
use crate::type_alias::Alias;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

pub(crate) const MAX_CONST_CALL_DEPTH: usize = 64;
pub(crate) const MAX_CONST_STEPS: usize = 100_000;

#[derive(Clone, Debug)]
pub(crate) struct Function {
    pub(crate) name: Name,
    pub(crate) params: Vec<(crate::const_fn_pattern::Pattern, Alias)>,
    pub(crate) receiver: Option<bool>,
    pub(crate) const_params: Vec<Name>,
    pub(crate) result: Alias,
    pub(crate) body: Vec<Statement>,
    pub(crate) environment: Option<std::sync::Arc<StructLayout>>,
    pub(crate) is_pub: bool,
    pub(crate) private_from: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) enum Statement {
    Assert(crate::const_assert::Assertion),
    Let(crate::const_fn_pattern::Pattern, Option<Alias>, ConstExpr),
    Assign(Name, Vec<Access>, Rule, ConstExpr),
    Match(ConstExpr, Vec<crate::const_fn_match::Arm>, Span),
    If(ConstExpr, Vec<Self>, Vec<Self>, Span),
    For(crate::const_fn_iter::Iteration, Vec<Self>),
    While(ConstExpr, Vec<Self>, Span),
    Break(Span),
    Continue(Span),
    Return(ConstExpr, Span),
}

#[derive(Clone, Debug)]
pub(crate) enum Access {
    Field(Name),
    Index(ConstExpr, Span),
}

pub(crate) fn invalid(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::InvalidConst, span, message)
}

pub(crate) fn register(decls: &[TopDecl], layout: &mut StructLayout, errors: &mut Vec<Diagnostic>) {
    for decl in decls {
        if let TopDecl::ConstFunction(function) = decl {
            let name = &function.name;
            if name.text == "m"
                || layout.const_fns.contains_key(&name.text)
                || crate::structs::existing_kind(&name.text, layout, &HashMap::new()).is_some()
            {
                errors.push(invalid(
                    name.span,
                    format!("duplicate or reserved const fn `{}`", name.text),
                ));
            } else {
                layout.const_fns.insert(name.text.clone(), function.clone());
            }
        }
    }
    for decl in decls {
        if let TopDecl::Const { name, value } = decl {
            layout
                .const_exprs
                .entry(name.text.clone())
                .or_insert_with(|| value.clone());
        }
    }
}

pub(crate) fn check(decls: &[TopDecl], layout: &StructLayout, errors: &mut Vec<Diagnostic>) {
    for decl in decls {
        if let TopDecl::ConstFunction(function) = decl
            && layout
                .const_fns
                .get(&function.name.text)
                .is_some_and(|registered| registered.name.span == function.name.span)
            && let Err(error) = crate::const_fn_check::function(function, layout)
        {
            errors.push(error);
        }
    }
}

pub(crate) fn evaluate(
    expr: &ConstExpr,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    if expr.has_value_branch()
        && let Err(error) =
            crate::const_fn_check::expr(expr, layout, &crate::const_fn_check::Locals::new(), 0)
    {
        errors.push(error);
        return None;
    }
    match crate::const_fn_eval::Evaluator::new(layout).expr(expr) {
        Ok(ConstValue::Integer(value)) => {
            if (i128::from(i32::MIN)..=i128::from(u32::MAX)).contains(&value) {
                Some(ConstValue::Word(value as u32))
            } else if (i128::from(i64::MIN)..=i128::from(u64::MAX)).contains(&value) {
                Some(ConstValue::Wide(value as u64))
            } else {
                errors.push(invalid(
                    Span::default(),
                    "constant integer is outside scalar range",
                ));
                None
            }
        }
        Ok(value) => Some(crate::const_enum_types::strip_tags(value)),
        Err(error) => {
            errors.push(error);
            None
        }
    }
}

pub(crate) fn check_names(function: &Function) -> Result<(), Diagnostic> {
    let mut names = HashSet::new();
    for name in &function.const_params {
        bind(&mut names, name)?;
    }
    for (index, (pattern, _)) in function.params.iter().enumerate() {
        if index == 0 && function.receiver.is_some() {
            names.insert("self".into());
        } else {
            pattern.names(&mut |name| bind(&mut names, name))?;
        }
    }
    check_block(&function.body, names)
}

fn bind(names: &mut HashSet<String>, name: &Name) -> Result<(), Diagnostic> {
    if matches!(name.text.as_str(), "m" | "self") || !names.insert(name.text.clone()) {
        Err(invalid(
            name.span,
            "duplicate, shadowed, or reserved const fn binding",
        ))
    } else {
        Ok(())
    }
}

fn check_block(body: &[Statement], mut names: HashSet<String>) -> Result<(), Diagnostic> {
    for statement in body {
        match statement {
            Statement::Let(pattern, ..) => pattern.names(&mut |name| bind(&mut names, name))?,
            Statement::Match(_, arms, _) => {
                for arm in arms {
                    let mut inner = names.clone();
                    for name in arm.bindings() {
                        bind(&mut inner, name)?;
                    }
                    check_block(&arm.body, inner)?;
                }
            }
            Statement::If(_, yes, no, _) => {
                check_block(yes, names.clone())?;
                check_block(no, names.clone())?;
            }
            Statement::While(_, body, _) => check_block(body, names.clone())?,
            Statement::For(iteration, body) => {
                let mut inner = names.clone();
                iteration
                    .pattern
                    .names(&mut |name| bind(&mut inner, name))?;
                check_block(body, inner)?;
            }
            _ => {}
        }
    }
    Ok(())
}
