use crate::const_expr::ConstExpr;
use crate::const_fn::invalid;
use crate::const_fn_check::Locals;
use crate::structs::StructLayout;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn index(
    value: &ConstExpr,
    length: Option<usize>,
    layout: &StructLayout,
    locals: &Locals,
    span: Span,
) -> Result<(), Diagnostic> {
    if (!locals.deferred || locals.generic_instance)
        && let Some(value) = locals.constant(value, layout)
    {
        let n = crate::const_fn_scalar::integer(&value, span)?;
        if n < 0 || length.is_some_and(|len| n >= len as i128) {
            return Err(invalid(span, "constant index out of bounds"));
        }
    }
    Ok(())
}
