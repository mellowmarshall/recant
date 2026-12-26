use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::impl_methods::token;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;

pub(crate) fn lower(
    function: &mut Cst,
    tokens: &mut Vec<Token>,
    owner: &str,
) -> Result<(), Diagnostic> {
    let id = function
        .kids
        .iter_mut()
        .find(|n| n.rule == Identifier)
        .unwrap();
    let name = Reader::new(tokens).name(id)?;
    *id = token(
        tokens,
        Identifier,
        &format!("{owner}::{}", name.text),
        name.span,
    );
    crate::assoc_consts::self_references(function, tokens, owner);
    let list = function
        .kids
        .iter_mut()
        .find(|n| n.rule == ConstFunctionParameters)
        .unwrap();
    for (index, param) in list
        .kids
        .iter_mut()
        .filter(|n| n.rule == ConstFunctionParameter)
        .enumerate()
    {
        if let Some(receiver) = param
            .kids
            .iter_mut()
            .find(|n| n.rule == ConstReceiverParameter)
        {
            let span = Reader::new(tokens).span(receiver);
            if index != 0 {
                return Err(invalid(span, "self must be the first const fn parameter"));
            }
            let id = token(tokens, Identifier, owner, span);
            receiver.kids.push(Cst {
                rule: ModernType,
                start: id.start,
                end: id.end,
                kids: vec![Cst {
                    rule: ModernNamedType,
                    start: id.start,
                    end: id.end,
                    kids: vec![id],
                }],
            });
        } else if kids(param, ConstBindingPattern)
            .first()
            .and_then(|pattern| kids(pattern, ConstNamePattern).first().copied())
            .and_then(|pattern| kids(pattern, Identifier).first().copied())
            .is_some_and(|id| Reader::new(tokens).name(id).is_ok_and(|n| n.text == "self"))
        {
            return Err(invalid(
                Reader::new(tokens).span(param),
                "use self or mut self for a const fn receiver",
            ));
        }
    }
    Ok(())
}

pub(crate) fn method_name(
    name: &Name,
    receiver: Option<&ConstValue>,
    layout: &StructLayout,
) -> Result<Name, Diagnostic> {
    let Some(method) = name.text.strip_prefix('.') else {
        if let Some(module) = layout
            .const_fns
            .get(&name.text)
            .and_then(|f| f.private_from.as_deref())
        {
            return Err(Diagnostic::new(
                recant_ast::diag::Code::PrivateItem,
                name.span,
                format!(
                    "cannot access private const function `{}` from module `{module}`",
                    crate::imports_span::strip_private_scope(&name.text)
                ),
            ));
        }
        return Ok(name.clone());
    };
    let Some(ConstValue::Record(owner, _) | ConstValue::Tag(owner, _)) = receiver else {
        return Err(invalid(
            name.span,
            "const method requires a struct receiver",
        ));
    };
    let full = format!("{}::{method}", crate::const_enum_types::bare(owner));
    let Some(function) = layout.const_fns.get(&full).filter(|f| f.receiver.is_some()) else {
        return Err(invalid(
            name.span,
            format!("unknown const receiver method `{full}`"),
        ));
    };
    if let Some(module) = &function.private_from {
        return Err(Diagnostic::new(
            recant_ast::diag::Code::PrivateItem,
            name.span,
            format!(
                "cannot access private associated const function `{}` from module `{module}`",
                crate::imports_span::strip_private_scope(&full)
            ),
        ));
    }
    Ok(Name {
        text: full,
        span: name.span,
    })
}
