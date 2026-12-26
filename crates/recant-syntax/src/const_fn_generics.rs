use crate::const_expr::{ConstArg, ConstExpr, ConstValue};
use crate::const_fn::{Function, invalid};
use crate::const_fn_check::{ExprType, Locals, expr};
use crate::const_fn_generic_types::{Inference, Length, infer, symbolic};
use crate::const_fn_records::{expect, member, placeholder, signature};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::{StructLayout, TopDecl};
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::borrow::Cow;
use std::collections::HashMap;

pub(crate) fn declaration_layout<'a>(
    function: &'a Function,
    layout: &'a StructLayout,
) -> Cow<'a, StructLayout> {
    let bound = function
        .const_params
        .iter()
        .map(|n| (n.text.clone(), Length::Symbolic(n.text.clone())))
        .collect();
    bind(function, layout, bound)
}

pub(crate) fn bind<'a>(
    function: &'a Function,
    layout: &'a StructLayout,
    bound: HashMap<String, Length>,
) -> Cow<'a, StructLayout> {
    let environment = function
        .environment
        .as_ref()
        .or(layout.const_fn_environment.as_ref());
    let base = environment.map(|e| e.as_ref()).unwrap_or(layout);
    if bound.is_empty() {
        return Cow::Borrowed(base);
    }
    let mut layout = base.clone();
    layout.const_fn_environment = Some(
        environment
            .cloned()
            .unwrap_or_else(|| std::sync::Arc::new(base.clone())),
    );
    for (name, value) in bound {
        layout.consts.remove(&name);
        layout.const_exprs.remove(&name);
        if let Length::Known(n) = value {
            layout
                .consts
                .insert(name.clone(), ConstValue::Scalar(ScalarType::U32, n.into()));
        }
        layout.generic_consts.insert(name, value);
    }
    Cow::Owned(layout)
}

pub(crate) fn can_infer_holes(name: &Name, layout: &StructLayout) -> bool {
    if let Some(method) = name.text.strip_prefix('.') {
        layout.const_fns.iter().any(|(key, function)| {
            function.receiver.is_some()
                && key
                    .rsplit_once("::")
                    .is_some_and(|(_, member)| member == method)
        })
    } else {
        layout.const_fns.contains_key(&name.text)
    }
}

pub(crate) fn layout_binds_underscore(layout: &StructLayout) -> bool {
    layout.bound_underscore
        || layout.consts.contains_key("_")
        || layout.const_exprs.contains_key("_")
        || layout.bad_consts.contains("_")
        || layout.generic_consts.contains_key("_")
        || layout.const_fns.contains_key("_")
        || layout.aliases.contains_key("_")
        || layout.types.contains_key("_")
        || layout.types.contains_key("enum _")
        || layout.bad_types.contains("_")
        || layout.bad_types.contains("enum _")
        || layout.generic_records.contains_key("_")
        || layout.scalar_vars.contains("_")
        || layout.array_lengths.contains_key("_")
        || layout.array_dims.contains_key("_")
        || layout.vars.contains("_")
        || layout.bad_vars.contains("_")
}

pub(crate) fn binds_underscore(tree: &Cst, tokens: &[Token]) -> bool {
    let reader = Reader::new(tokens);
    header_kids(tree, Rule::Declaration)
        .into_iter()
        .filter_map(|d| d.kids.first())
        .filter(|d| {
            matches!(
                d.rule,
                Rule::ConstDeclaration
                    | Rule::ConstFunction
                    | Rule::TypeAlias
                    | Rule::StructDefinition
                    | Rule::EnumDefinition
                    | Rule::VariableDeclaration
                    | Rule::ArrayDeclaration
                    | Rule::StructDeclaration
                    | Rule::EnumDeclaration
            )
        })
        .chain(header_kids(tree, Rule::ImportDeclaration))
        .chain(kids(tree, Rule::Procedure))
        .any(|node| {
            let ids = kids(node, Rule::Identifier);
            let id = if matches!(node.rule, Rule::StructDeclaration | Rule::EnumDeclaration) {
                ids.last()
            } else {
                ids.first()
            };
            id.and_then(|id| reader.name(id).ok())
                .is_some_and(|name| name.text == "_")
        })
}

pub(crate) fn decls_bind_underscore(decls: &[TopDecl]) -> bool {
    decls.iter().any(|decl| match decl {
        TopDecl::ConstFunction(f) => f.name.text == "_",
        TopDecl::EnumDef { name, .. }
        | TopDecl::Const { name, .. }
        | TopDecl::StructDef { name, .. }
        | TopDecl::StructVar { name, .. }
        | TopDecl::Array { name, .. }
        | TopDecl::Scalar { name, .. } => name.text == "_",
        TopDecl::ConstAssert(_) => false,
    })
}

pub(crate) fn bindings(
    function: &Function,
    explicit: Option<Vec<Option<Length>>>,
    args: &[ExprType],
    layout: &StructLayout,
    span: Span,
) -> Result<HashMap<String, Length>, Diagnostic> {
    if args.len() != function.params.len() {
        return Err(invalid(span, "const fn arity mismatch"));
    }
    if function.const_params.is_empty() && explicit.is_none() {
        return Ok(HashMap::new());
    }
    let mut bound = HashMap::new();
    let partial = explicit.is_some();
    let infer_needed = if let Some(values) = explicit {
        if function.const_params.is_empty() || values.len() != function.const_params.len() {
            return Err(invalid(span, "const fn const argument arity mismatch"));
        }
        let mut missing = false;
        for (name, value) in function.const_params.iter().zip(values) {
            if let Some(value) = value {
                bound.insert(name.text.clone(), value);
            } else {
                missing = true;
            }
        }
        missing
    } else {
        true
    };
    if infer_needed {
        let mode = Inference {
            params: &function.const_params,
            partial,
        };
        let value = if partial { member } else { placeholder };
        for ((_, alias), arg) in function.params.iter().zip(args) {
            infer(
                &alias.kind,
                &value(arg.clone(), span)?,
                mode,
                &mut bound,
                function.environment.as_deref().unwrap_or(layout),
                span,
                0,
            )?;
        }
    }
    for name in &function.const_params {
        if !bound.contains_key(&name.text) {
            return Err(invalid(
                span,
                format!(
                    "cannot infer const fn parameter `{}`; use explicit const arguments",
                    name.text
                ),
            ));
        }
    }
    Ok(bound)
}

pub(crate) fn call_type(
    name: &Name,
    const_args: Option<&[ConstArg]>,
    args: &[ConstExpr],
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<ExprType, Diagnostic> {
    if crate::const_fixed::is_const_fixed_call(name) {
        let args = args
            .iter()
            .map(|a| expr(a, layout, locals, depth))
            .collect::<Result<Vec<_>, _>>()?;
        return crate::const_fixed::check_const_fixed(name, const_args.is_some(), &args);
    }
    if crate::const_fn_from_bytes::is_call(name) {
        let args = args
            .iter()
            .map(|a| expr(a, layout, locals, depth))
            .collect::<Result<Vec<_>, _>>()?;
        return crate::const_fn_from_bytes::check(name, const_args.is_some(), &args);
    }
    if !layout.const_fns.contains_key(&name.text)
        && let Some(result) = crate::const_enum_check::call(name, args, layout, locals, depth)
    {
        return crate::const_enum_types::no_const_args(const_args.is_some(), name.span).and(result);
    }
    let receiver = if name.text.starts_with('.') {
        args.first()
            .map(|arg| expr(arg, layout, locals, depth))
            .transpose()?
    } else {
        None
    };
    if let Some(ty) = &receiver
        && crate::const_fn_builtins::applies(ty)
    {
        let rest = args[1..]
            .iter()
            .map(|a| expr(a, layout, locals, depth))
            .collect::<Result<Vec<_>, _>>()?;
        let method = name.text.trim_start_matches('.');
        let consts = match const_args {
            Some(values)
                if crate::const_fn_array_combinators::const_arity(method) == values.len() =>
            {
                Some(lengths(values, name.span, layout, locals, depth)?)
            }
            Some(values) => Some(vec![Length::Known(0); values.len()]),
            None => None,
        };
        let result = crate::const_fn_builtins::check(name, consts.as_deref(), ty, &rest)?;
        if result == ExprType::Unknown
            && crate::const_fn_array_combinators::is_combinator(method)
            && let Some(value) = locals.constant(
                &ConstExpr::Call(name.clone(), const_args.map(<[_]>::to_vec), args.to_vec()),
                layout,
            )
        {
            return Ok(crate::const_fn_check::value_type(&value));
        }
        return Ok(result);
    }
    let tag = match &receiver {
        Some(ExprType::Tag(key)) => Some(ConstValue::Tag(key.clone(), 0)),
        _ => None,
    };
    let receiver = match &receiver {
        Some(ExprType::Aggregate(value)) => Some(value),
        _ => tag.as_ref(),
    };
    let name = &crate::const_impl_fns::method_name(name, receiver, layout)?;
    let function = layout
        .const_fns
        .get(&name.text)
        .ok_or_else(|| invalid(name.span, "constant expressions can call only const fn"))?;
    let explicit = const_args
        .map(|args| user_lengths(args, name.span, layout, locals, depth))
        .transpose()?;
    let args = args
        .iter()
        .map(|a| expr(a, layout, locals, depth))
        .collect::<Result<Vec<_>, _>>()?;
    let bound = bindings(function, explicit, &args, layout, name.span)?;
    let instantiated = bind(function, layout, bound);
    for ((_, alias), actual) in function.params.iter().zip(args) {
        expect(
            &signature(alias, &instantiated, name.span)?,
            &actual,
            name.span,
        )?;
    }
    let result = signature(&function.result, &instantiated, name.span)?;
    if !function.const_params.is_empty() && !locals.type_calls.contains(&function.name.text) {
        if locals.type_calls.len() >= crate::const_fn::MAX_CONST_CALL_DEPTH {
            return Err(invalid(name.span, "MAX_CONST_CALL_DEPTH (64) exceeded"));
        }
        crate::const_fn_check::function_in(function, &instantiated, locals)?;
    }
    Ok(result)
}

fn length(
    arg: &ConstExpr,
    span: Span,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<Length, Diagnostic> {
    let ty = expr(arg, layout, locals, depth)?;
    crate::const_fn_types::expect_scalar(ScalarType::U32, &ty, span)?;
    if let Some(s) = symbolic(arg, layout) {
        return Ok(match s {
            Some(s) => Length::Symbolic(s),
            None => Length::Deferred,
        });
    }
    argument(arg, span, &mut |e| {
        locals
            .constant(e, layout)
            .ok_or_else(|| invalid(span, "const fn argument must be constant"))
    })
    .map(Length::Known)
}

fn lengths(
    args: &[ConstArg],
    span: Span,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<Vec<Length>, Diagnostic> {
    args.iter()
        .map(|arg| length(&arg.expr, span, layout, locals, depth))
        .collect()
}

fn user_lengths(
    args: &[ConstArg],
    span: Span,
    layout: &StructLayout,
    locals: &Locals,
    depth: usize,
) -> Result<Vec<Option<Length>>, Diagnostic> {
    args.iter()
        .map(|arg| {
            if arg.is_hole(layout, |n| locals.contains_key(n)) {
                Ok(None)
            } else {
                length(&arg.expr, span, layout, locals, depth).map(Some)
            }
        })
        .collect()
}

pub(crate) fn number(value: ConstValue, span: Span) -> Result<u32, Diagnostic> {
    if matches!(value, ConstValue::Scalar(ty, _) if ty != ScalarType::U32 && ty != ScalarType::Word)
    {
        return Err(invalid(span, "expected a u32 const argument"));
    }
    u32::try_from(crate::const_fn_scalar::integer(&value, span)?)
        .map_err(|_| invalid(span, "const argument is outside u32 range"))
}

pub(crate) fn argument(
    expr: &ConstExpr,
    span: Span,
    eval: &mut impl FnMut(&ConstExpr) -> Result<ConstValue, Diagnostic>,
) -> Result<u32, Diagnostic> {
    use crate::grammar::Rule;
    if let ConstExpr::Bin(op, _, a, b) = expr
        && matches!(op, Rule::Plus | Rule::Minus | Rule::Times)
    {
        let a = argument(a, span, eval)?;
        let b = argument(b, span, eval)?;
        return match op {
            Rule::Plus => a.checked_add(b),
            Rule::Minus => a.checked_sub(b),
            _ => a.checked_mul(b),
        }
        .ok_or_else(|| invalid(span, "const argument is outside u32 range"));
    }
    number(eval(expr)?, span)
}
