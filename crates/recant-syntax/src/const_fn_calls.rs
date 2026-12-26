use crate::const_expr::{ConstArg, ConstExpr, ConstValue};
use crate::const_fn::{MAX_CONST_CALL_DEPTH, invalid};
use crate::const_fn_check::value_type;
use crate::const_fn_eval::{Control, Evaluator};
use crate::const_fn_generic_types::Length;
use crate::const_fn_generics::{argument, bind, bindings, can_infer_holes};
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;

impl Evaluator<'_> {
    pub(crate) fn call(
        &mut self,
        name: &Name,
        const_args: Option<&[ConstArg]>,
        args: &[ConstExpr],
    ) -> Result<ConstValue, Diagnostic> {
        self.step(name.span)?;
        if crate::const_fixed::is_const_fixed_call(name) {
            let values = args
                .iter()
                .map(|a| self.expr(a))
                .collect::<Result<Vec<_>, _>>()?;
            return crate::const_fixed::eval_const_fixed(name, const_args.is_some(), &values);
        }
        if crate::const_fn_from_bytes::is_call(name) {
            let values = args
                .iter()
                .map(|a| self.expr(a))
                .collect::<Result<Vec<_>, _>>()?;
            return crate::const_fn_from_bytes::eval(name, const_args.is_some(), &values);
        }
        if !self.layout.const_fns.contains_key(&name.text)
            && let Some(result) = self.variant_call(name, args)
        {
            return crate::const_enum_types::no_const_args(const_args.is_some(), name.span)
                .and(result);
        }
        if self.depth >= MAX_CONST_CALL_DEPTH {
            return Err(invalid(name.span, "MAX_CONST_CALL_DEPTH (64) exceeded"));
        }
        let mut first_hole = None;
        let explicit = const_args
            .map(|args| {
                args.iter()
                    .map(|a| {
                        if a.is_hole(self.layout, |n| self.locals.contains_key(n))
                            && can_infer_holes(name, self.layout)
                        {
                            first_hole.get_or_insert(&a.expr);
                            Ok(None)
                        } else {
                            argument(&a.expr, name.span, &mut |e| self.expr(e))
                                .map(|n| Some(Length::Known(n)))
                        }
                    })
                    .collect::<Result<Vec<_>, Diagnostic>>()
            })
            .transpose()?;
        let values = args
            .iter()
            .map(|a| self.expr(a))
            .collect::<Result<Vec<_>, _>>()?;
        if name.text.starts_with('.')
            && let Some(receiver) = values.first()
            && crate::const_fn_builtins::applies_value(receiver)
        {
            if let Some(hole) = first_hole {
                let _ = self.expr(hole)?;
            }
            let explicit = explicit.map(|args| {
                args.into_iter()
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default()
            });
            return crate::const_fn_builtins::eval(name, explicit.as_deref(), &values);
        }
        let name = &crate::const_impl_fns::method_name(name, values.first(), self.layout)?;
        let function = self.layout.const_fns.get(&name.text).ok_or_else(|| {
            invalid(
                name.span,
                "only const fn calls are allowed in constant expressions",
            )
        })?;
        let types = values.iter().map(value_type).collect::<Vec<_>>();
        let bound = bindings(function, explicit, &types, self.layout, name.span)?;
        let layout = bind(function, self.layout, bound);
        if !function.const_params.is_empty() && !self.type_probe {
            let mut locals = crate::const_fn_check::Locals::new();
            locals.type_calls = self.type_calls.clone();
            crate::const_fn_check::function_in(function, &layout, &locals)?;
        }
        let mut callee = Evaluator::new(&layout);
        callee.type_probe = self.type_probe;
        callee.steps = self.steps;
        callee.depth = self.depth + 1;
        callee.nesting = self.nesting;
        callee.resolving = self.resolving.clone();
        callee.type_calls = self.type_calls.clone();
        callee.type_calls.insert(function.name.text.clone());
        for ((param, alias), value) in function.params.iter().zip(values) {
            let shape = crate::const_record_types::shape(&alias.kind, &layout, name.span, 0)?;
            let value = callee.coerce_shape(&shape, value, name.span)?;
            callee.bind_item(param, &value)?;
        }
        let result_type =
            crate::const_record_types::shape(&function.result.kind, &layout, name.span, 0)?;
        let result = callee.block(&function.body).and_then(|result| {
            let Control::Return(value) = result else {
                return Err(invalid(
                    name.span,
                    "const fn reached its end without a return",
                ));
            };
            callee.coerce_shape(&result_type, value, name.span)
        });
        self.steps = callee.steps;
        result
    }
}
