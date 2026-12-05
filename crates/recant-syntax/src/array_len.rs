use crate::const_expr::{ConstExpr, ConstValue};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::VarKind;
use crate::read::{Reader, kids};
use recant_ast::diag::{Code, Diagnostic};

impl Reader<'_> {
    pub(crate) fn array_length(&self, n: &Cst) -> Result<Option<ConstExpr>, Diagnostic> {
        let element = kids(n, Rule::ArrayElement).first().copied();
        if element.is_some_and(|e| !kids(e, Rule::Identifier).is_empty()) {
            return Err(Diagnostic::new(
                Code::StructKind,
                self.span(n),
                "indexed len cannot select fields on an array element",
            ));
        }
        let target = element.unwrap_or(n);
        let depth = element.map_or(0, |e| kids(e, Rule::Expression).len());
        let [place] = kids(target, Rule::Place)[..] else {
            return Ok(None);
        };
        let mut path = self.place(place)?;
        self.locals.borrow().record_path(&mut path);
        let const_dims = self
            .locals
            .borrow()
            .structs
            .consts
            .get(&path[0].text)
            .and_then(|v| match v {
                ConstValue::Array(_, _, dims) => Some(dims.clone()),
                _ => None,
            });
        if let Some(dims) = const_dims {
            return self.indexed_length(target, &dims, depth).map(Some);
        }
        if !self.locals.borrow().arrays.contains_key(&path[0].text)
            && !self
                .locals
                .borrow()
                .array_params
                .contains_key(&path[0].text)
            && self.locals.borrow().struct_type_of(&path[0].text).is_none()
        {
            return Ok(Some(ConstExpr::ArrayLength(
                path,
                kids(target, Rule::Expression)
                    .into_iter()
                    .map(|e| self.const_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
                self.span(n),
            )));
        }
        let mut locals = self.locals.borrow_mut();
        let arg = locals.arg_place(path);
        if matches!(arg.kind, VarKind::GlobalArray(..) | VarKind::ArrayParam(..)) {
            drop(locals);
            return self.indexed_length(target, &arg.dims, depth).map(Some);
        }
        let len = match arg.kind {
            VarKind::GlobalStruct(ref ty) | VarKind::StructParam(ref ty) if depth == 0 => {
                crate::record_arrays::length(&locals.structs, ty, self.span(n), &mut Vec::new())
            }
            _ => None,
        };
        len.map(|len| Some(ConstExpr::Lit(ConstValue::Word(len))))
            .ok_or_else(|| {
                Diagnostic::new(
                    Code::ArrayKind,
                    self.span(n),
                    "len requires a fixed-length array or byte string",
                )
            })
    }
}

pub(crate) fn evaluate(
    layout: &crate::structs::StructLayout,
    path: &[recant_ast::ast::Name],
    depth: usize,
    span: recant_ast::span::Span,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    let base = &path[0].text;
    let len = if path.len() == 1 {
        if let Some(ConstValue::Bytes(bytes)) = layout.consts.get(base) {
            (depth == 0).then_some(bytes.len() as u32)
        } else if let Some(ConstValue::Array(_, _, dims)) = layout.consts.get(base) {
            dims.get(depth).copied()
        } else if let Some(dims) = layout.array_dims.get(base) {
            dims.get(depth).copied()
        } else if let Some(len) = layout.array_lengths.get(base) {
            (depth == 0).then_some(*len)
        } else if depth == 0 {
            layout
                .instances
                .get(base)
                .and_then(|i| crate::record_arrays::length(layout, &i.type_name, span, errors))
        } else {
            None
        }
    } else {
        let rel = path[1..]
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join(".");
        layout.instances.get(base).and_then(|i| {
            i.arrays
                .get(&rel)
                .and_then(|(name, len, _)| {
                    layout
                        .array_dims
                        .get(name)
                        .and_then(|d| d.get(depth))
                        .copied()
                        .or_else(|| (depth == 0).then_some(*len))
                })
                .or_else(|| {
                    (depth == 0)
                        .then(|| {
                            i.sub_structs
                                .get(&rel)
                                .and_then(|n| layout.instances.get(n))
                                .and_then(|i| {
                                    crate::record_arrays::length(layout, &i.type_name, span, errors)
                                })
                        })
                        .flatten()
                })
        })
    };
    if let Some(len) = len {
        Some(ConstValue::Word(len))
    } else {
        errors.push(Diagnostic::new(
            Code::InvalidConst,
            span,
            "len requires a fixed-length array or byte string",
        ));
        None
    }
}
