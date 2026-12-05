use crate::const_expr::{ConstExpr, ConstValue};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::VarKind;
use crate::read::{Reader, kids};
use recant_ast::diag::{Code, Diagnostic};

impl Reader<'_> {
    pub(crate) fn array_length(&self, n: &Cst) -> Result<Option<ConstExpr>, Diagnostic> {
        let [place] = kids(n, Rule::Place)[..] else {
            return Ok(None);
        };
        let mut path = self.place(place)?;
        self.locals.borrow().record_path(&mut path);
        if !self.locals.borrow().arrays.contains_key(&path[0].text)
            && !self
                .locals
                .borrow()
                .array_params
                .contains_key(&path[0].text)
            && self.locals.borrow().struct_type_of(&path[0].text).is_none()
        {
            return Ok(Some(ConstExpr::ArrayLength(path, self.span(n))));
        }
        let mut locals = self.locals.borrow_mut();
        let arg = locals.arg_place(path);
        let len = match arg.kind {
            VarKind::GlobalArray(len, _) | VarKind::ArrayParam(len, _) => Some(len),
            VarKind::GlobalStruct(ref ty) | VarKind::StructParam(ref ty) => {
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
    span: recant_ast::span::Span,
    errors: &mut Vec<Diagnostic>,
) -> Option<ConstValue> {
    let base = &path[0].text;
    let len = if path.len() == 1 {
        if let Some(ConstValue::Bytes(bytes)) = layout.consts.get(base) {
            Some(bytes.len() as u32)
        } else if let Some(ConstValue::Array(_, values)) = layout.consts.get(base) {
            Some(values.len() as u32)
        } else if let Some(len) = layout.array_lengths.get(base) {
            Some(*len)
        } else {
            layout
                .instances
                .get(base)
                .and_then(|i| crate::record_arrays::length(layout, &i.type_name, span, errors))
        }
    } else {
        let rel = path[1..]
            .iter()
            .map(|n| n.text.as_str())
            .collect::<Vec<_>>()
            .join(".");
        layout.instances.get(base).and_then(|i| {
            i.arrays.get(&rel).map(|(_, len, _)| *len).or_else(|| {
                i.sub_structs
                    .get(&rel)
                    .and_then(|n| layout.instances.get(n))
                    .and_then(|i| crate::record_arrays::length(layout, &i.type_name, span, errors))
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
