use crate::const_expr::ConstExpr;
use crate::const_fn::{Function, Statement, invalid};
use crate::structs::StructLayout;
use recant_ast::diag::Diagnostic;
use std::collections::HashMap;

pub(crate) fn function(function: &Function, layout: &StructLayout) -> Result<(), Diagnostic> {
    let mut locals: HashMap<_, _> = function
        .params
        .iter()
        .map(|(n, _)| (n.text.clone(), false))
        .collect();
    block(&function.body, layout, &mut locals)
}

fn block(
    body: &[Statement],
    layout: &StructLayout,
    locals: &mut HashMap<String, bool>,
) -> Result<(), Diagnostic> {
    for statement in body {
        match statement {
            Statement::Let(name, mutable, _, value) => {
                expr(value, layout)?;
                locals.insert(name.text.clone(), *mutable);
            }
            Statement::Assign(name, _, value) => {
                if locals.get(&name.text) != Some(&true) {
                    return Err(invalid(
                        name.span,
                        "assignment requires a mutable const fn local",
                    ));
                }
                expr(value, layout)?;
            }
            Statement::If(cond, yes, no, _) => {
                expr(cond, layout)?;
                block(yes, layout, &mut locals.clone())?;
                block(no, layout, &mut locals.clone())?;
            }
            Statement::For(name, lo, hi, _, body) => {
                expr(lo, layout)?;
                expr(hi, layout)?;
                let mut inner = locals.clone();
                inner.insert(name.text.clone(), false);
                block(body, layout, &mut inner)?;
            }
            Statement::Return(value, _) => expr(value, layout)?,
        }
    }
    Ok(())
}

fn expr(value: &ConstExpr, layout: &StructLayout) -> Result<(), Diagnostic> {
    match value {
        ConstExpr::Call(name, args) => {
            let Some(function) = layout.const_fns.get(&name.text) else {
                return Err(invalid(
                    name.span,
                    "constant expressions can call only const fn",
                ));
            };
            if args.len() != function.params.len() {
                return Err(invalid(name.span, "const fn arity mismatch"));
            }
            for arg in args {
                expr(arg, layout)?;
            }
        }
        ConstExpr::Unary(_, _, a)
        | ConstExpr::Cast(_, a, _)
        | ConstExpr::Typed(_, a, _)
        | ConstExpr::ByteLength(a, _) => expr(a, layout)?,
        ConstExpr::Bin(_, _, a, b) | ConstExpr::ByteIndex(a, b, _) => {
            expr(a, layout)?;
            expr(b, layout)?;
        }
        ConstExpr::NotConst(span, what) => {
            return Err(invalid(*span, format!("{what} is not constant")));
        }
        _ => {}
    }
    Ok(())
}
