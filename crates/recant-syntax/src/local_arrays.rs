use crate::arrays::{ArrayAccessKind, ArrayInfo, ArrayLayout};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::{Locals, Open, desugar};
use crate::structs::{FieldKind, StructLayout};
use crate::types::ScalarType;
use recant_ast::ast::{Expr, ExprKind, Name};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn present(node: &Cst, tokens: &[crate::lexer::Token], layout: &StructLayout) -> bool {
    if matches!(node.rule, Rule::LocalStatement | Rule::LetStatement) {
        if !kids(node, Rule::ModernArrayType).is_empty()
            || !kids(node, Rule::ModernSimdType).is_empty()
        {
            return true;
        }
        if kids(node, Rule::ModernNamedType)
            .first()
            .and_then(|ty| kids(ty, Rule::Identifier).first().copied())
            .and_then(|id| Reader::new(tokens).name(id).ok())
            .is_some_and(|name| layout.type_has_arrays(&name.text))
        {
            return true;
        }
    }
    node.kids.iter().any(|child| present(child, tokens, layout))
}

impl Locals {
    fn allocate_array(&mut self, name: Name, len: u32, ty: ScalarType) {
        self.taken.insert(name.text.clone());
        self.arrays.insert(name.text.clone(), (len, ty));
        self.local_arrays.push((name, len, ty));
    }

    pub(crate) fn allocate_record_arrays(&mut self, root: &Name, ty: &str) -> Vec<Name> {
        let mut fields = Vec::new();
        array_fields(&self.structs, ty, &root.text, &mut fields);
        let mut names = Vec::new();
        for (text, len, ty, dims) in fields {
            if len == 0 {
                continue;
            }
            self.structs.array_dims.insert(text.clone(), dims);
            let name = Name {
                text,
                span: root.span,
            };
            self.allocate_array(name.clone(), len, ty);
            names.push(name);
        }
        names
    }

    pub(crate) fn append_local_arrays(&mut self, layout: &mut ArrayLayout) {
        let mut next = layout
            .arrays
            .values()
            .filter_map(|a| {
                a.len
                    .checked_mul(a.elem_ty.words())
                    .and_then(|n| a.base.checked_add(n))
            })
            .max()
            .unwrap_or(0);
        for (name, len, elem_ty) in &self.local_arrays {
            let Some(end) = len
                .checked_mul(elem_ty.words())
                .and_then(|n| next.checked_add(n))
            else {
                self.errors.push(Diagnostic::new(
                    Code::ArraySize,
                    name.span,
                    "local array memory exceeds 2^32 - 1 words",
                ));
                continue;
            };
            layout.arrays.insert(
                name.text.clone(),
                ArrayInfo {
                    base: next,
                    len: *len,
                    elem_ty: *elem_ty,
                },
            );
            next = end;
        }
    }
}

fn array_fields(
    layout: &StructLayout,
    ty: &str,
    prefix: &str,
    out: &mut Vec<(String, u32, ScalarType, Vec<u32>)>,
) {
    for field in &layout.types[ty].fields {
        let path = format!("{prefix}.{}", field.name);
        match &field.kind {
            FieldKind::Array { len, elem_ty, dims } => {
                out.push((path, *len, *elem_ty, dims.clone()))
            }
            FieldKind::Struct { type_name } => array_fields(layout, type_name, &path, out),
            _ => {}
        }
    }
}

impl Reader<'_> {
    pub(crate) fn array_binding(&self, node: &Cst) -> Result<Vec<Name>, Diagnostic> {
        let name = self.name(kids(node, Rule::Identifier)[0])?;
        let ty = kids(node, Rule::ModernArrayType)[0];
        let (elem_ty, size) = self.array_type(ty)?;
        let mut locals = self.locals.borrow_mut();
        if locals.declared_shadow_kind(&name.text).is_some()
            || locals.is_param(&name.text)
            || locals.open.iter().any(|o| o.source == name.text)
            || locals.arm_bindings.iter().any(|(n, _, _)| n == &name.text)
        {
            return Err(Diagnostic::new(
                Code::Shadow,
                name.span,
                "local array shadows a declaration, parameter, enclosing local, or match binding",
            ));
        }
        let is_simd = crate::ed2027_simd::is_simd_node(node);
        let len = locals.const_word(&size).unwrap_or(0);
        let mut simd_errs = Vec::new();
        if is_simd {
            crate::ed2027_simd::validate_simd(
                elem_ty,
                (len > 0).then_some(len),
                self.span(ty),
                size.span(),
                &mut simd_errs,
            );
        }
        crate::simd_calls::validate_nested_simd(ty, self, &locals.structs, &mut simd_errs);
        if let Some(err) = simd_errs.into_iter().next() {
            return Err(err);
        }
        if len == 0 {
            return Err(Diagnostic::new(
                Code::ArraySize,
                size.span(),
                "local arrays must have length at least 1",
            ));
        }
        let slot = locals.fresh_temp("$local_array", name.span);
        locals.slots.pop();
        let dims = crate::multi_dim::dimensions(&size, &locals.structs, &mut Vec::new())
            .unwrap_or_default();
        locals.structs.array_dims.insert(slot.text.clone(), dims);
        locals.allocate_array(slot.clone(), len, elem_ty);
        if is_simd {
            locals.simd.locals.insert(slot.text.clone());
        }
        if self.secret(node) {
            locals.secret.insert(slot.text.clone());
            locals.secret_params.insert(slot.text.clone());
        }
        locals.open.push(Open {
            record: Some(slot.text.clone()),
            source: name.text,
            slot: slot.text.clone(),
            index: false,
            ty: elem_ty,
        });
        self.has_arrays.set(true);
        Ok(vec![slot])
    }

    pub(crate) fn local_zeroes(&self, names: &[Name], span: Span) -> Vec<RawStmt> {
        let mut out = Vec::new();
        let mut locals = self.locals.borrow_mut();
        for name in names {
            let Some(&(len, ty)) = locals.arrays.get(&name.text) else {
                out.push(desugar::zero(name, span));
                continue;
            };
            self.has_arrays.set(true);
            let word = locals.fresh_temp("$array_zero", span);
            let index = locals.fresh_temp("$array_index", span);
            let mut body = Vec::new();
            for lane in 0..ty.words() {
                let read = RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Counted {
                        x: word.clone(),
                        lane,
                    },
                    array: name.clone(),
                    index: Expr {
                        kind: ExprKind::Var(index.clone()),
                        span,
                    },
                    inverted: false,
                    span,
                };
                body.extend([read, desugar::zero(&word, span)]);
            }
            out.push(desugar::zero(&word, span));
            out.extend(desugar::for_loop(&index, 0, len - 1, body, span, span));
        }
        out
    }
}
