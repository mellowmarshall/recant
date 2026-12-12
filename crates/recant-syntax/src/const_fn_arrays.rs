use crate::const_expr::{ConstExpr, ConstValue};
use crate::const_fn_eval::Evaluator;
use crate::type_alias::Alias;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl ConstExpr {
    pub(crate) fn is_closed(&self, layout: &crate::structs::StructLayout) -> bool {
        match self {
            Self::Name(name) => {
                layout.consts.contains_key(&name.text)
                    || layout.const_exprs.contains_key(&name.text)
            }
            Self::Record(_, fields, base, _) => fields
                .iter()
                .map(|(_, e)| e)
                .chain(base.as_deref())
                .all(|e| e.is_closed(layout)),
            Self::Field(e, _) => e.is_closed(layout),
            Self::Call(name, const_args, args) => {
                let allow_holes = crate::const_fn_generics::can_infer_holes(name, layout);
                args.iter().all(|e| e.is_closed(layout))
                    && const_args.iter().flatten().all(|arg| {
                        (allow_holes && arg.is_hole(layout, |_| false))
                            || arg.expr.is_closed(layout)
                    })
            }
            Self::NotConst(..) | Self::Branch(..) => false,
            Self::Typed(_, e, _)
            | Self::Cast(_, e, _)
            | Self::Unary(_, _, e)
            | Self::ByteLength(e, _) => e.is_closed(layout),
            Self::Bin(_, _, a, b) | Self::ByteIndex(a, b, _) => {
                a.is_closed(layout) && b.is_closed(layout)
            }
            Self::ArrayLength(path, indices, _) => {
                (layout.consts.contains_key(&path[0].text)
                    || layout.const_exprs.contains_key(&path[0].text))
                    && indices.iter().all(|e| e.is_closed(layout))
            }
            Self::Array(..) | Self::Comprehension(..) => false,
            _ => true,
        }
    }

    pub(crate) fn needs_evaluator(&self) -> bool {
        match self {
            Self::Branch(..)
            | Self::Call(..)
            | Self::Comprehension(..)
            | Self::Record(..)
            | Self::Field(..)
            | Self::ArrayLength(..) => true,
            Self::Typed(_, inner, _)
            | Self::Cast(_, inner, _)
            | Self::Unary(_, _, inner)
            | Self::ByteLength(inner, _) => inner.needs_evaluator(),
            Self::Array(values, repeat, _) => values
                .iter()
                .chain(repeat.as_deref())
                .any(Self::needs_evaluator),
            Self::Bin(_, _, a, b) => {
                a.needs_evaluator()
                    || b.needs_evaluator()
                    || matches!(**a, Self::Array(..))
                    || matches!(**b, Self::Array(..))
            }
            Self::ByteIndex(a, b, _) => {
                a.needs_evaluator() || b.needs_evaluator() || matches!(**a, Self::Array(..))
            }
            _ => false,
        }
    }
}

impl Evaluator<'_> {
    pub(crate) fn typed(
        &mut self,
        alias: &Alias,
        expr: &ConstExpr,
        span: Span,
    ) -> Result<ConstValue, Diagnostic> {
        self.typed_record(alias, expr, span)
    }
}
