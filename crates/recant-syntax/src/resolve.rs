//! Place, scalar, array, `const`, and nested `struct` resolution on
//! [`crate::scoped::Locals`] (dotted field path resolution lives in
//! [`crate::resolve_path`]).

use recant_ast::ast::{Expr, ExprKind};

use crate::params::{Arg, VarKind};
use crate::resolve_path::{PathTarget, path_span, path_text};
use crate::scoped::Locals;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::Name;
use recant_ast::diag::Code;
use recant_ast::span::Span;

impl Locals {
    pub(crate) fn struct_type_of(&self, name: &str) -> Option<&str> {
        let name = self.record_slot(name).unwrap_or(name);
        self.struct_params
            .get(name)
            .map(String::as_str)
            .or_else(|| {
                self.structs
                    .vars
                    .contains(name)
                    .then(|| self.structs.instances.get(name))
                    .flatten()
                    .map(|sv| sv.type_name.as_str())
            })
    }

    fn resolve_scalar(&mut self, x: Name) -> (Name, bool, Option<ScalarType>) {
        if let Some((_, arg, ty)) = self
            .arm_bindings
            .iter()
            .rev()
            .find(|(name, _, _)| name == &x.text)
        {
            if let VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) = &arg.kind {
                let message = format!(
                    "`{}` is a struct of type `{ty}` and cannot be used as a scalar variable; access a field with `{}.<field>`",
                    x.text, x.text
                );
                self.suppressed.insert(x.text.clone());
                self.refuse(Code::StructKind, x.span, message);
                return (x, false, None);
            }
            return (
                Name {
                    text: arg.name.text.clone(),
                    span: x.span,
                },
                false,
                Some(*ty),
            );
        }
        if let Some(o) = self
            .open
            .iter()
            .rev()
            .find(|o| o.source == x.text)
            .filter(|o| o.record.is_none())
        {
            let name = Name {
                text: o.slot.clone(),
                span: x.span,
            };
            return (name, o.index, Some(o.ty));
        }
        if let Some(&ty) = self.scalar_params.get(&x.text) {
            return (x, false, Some(ty));
        }
        if self.structs.scalar_vars.contains(&x.text) {
            let ty = self
                .structs
                .scalar_types
                .get(&x.text)
                .copied()
                .unwrap_or_default();
            return (x, false, Some(ty));
        }
        if self
            .record_slot(&x.text)
            .is_some_and(|s| self.arrays.contains_key(s))
            || self.array_params.contains_key(&x.text)
            || self.arrays.contains_key(&x.text)
        {
            self.suppressed.insert(x.text.clone());
            self.refuse(
                Code::ArrayKind,
                x.span,
                format!(
                    "`{}` is an array and cannot be used as a scalar variable; index it with `{}[e]`",
                    x.text, x.text
                ),
            );
            return (x, false, None);
        }
        if let Some(ty) = self.struct_type_of(&x.text).map(str::to_string) {
            self.suppressed.insert(x.text.clone());
            self.refuse(
                Code::StructKind,
                x.span,
                format!(
                    "`{}` is a struct of type `{ty}` and cannot be used as a scalar variable; access a field with `{}.<field>`",
                    x.text, x.text
                ),
            );
            return (x, false, None);
        }
        if self.bad_struct_params.contains(&x.text) || self.structs.bad_vars.contains(&x.text) {
            self.suppressed.insert(x.text.clone());
            return (x, false, None);
        }
        if self.structs.types.contains_key(&x.text) || self.structs.bad_types.contains(&x.text) {
            self.suppressed.insert(x.text.clone());
            self.refuse(
                Code::StructKind,
                x.span,
                format!("`{}` is a struct type, not a scalar variable", x.text),
            );
            return (x, false, None);
        }
        self.free.push(x.clone());
        (x, false, None)
    }

    fn expect_scalar_path(&mut self, path: &[Name]) -> (Name, Option<ScalarType>) {
        let source = path_text(path);
        let full = path_span(path);
        match self.resolve_path(path) {
            PathTarget::Scalar { name, ty, .. } => (name, Some(ty)),
            PathTarget::Array { name, .. } => {
                self.suppressed.insert(name.text.clone());
                self.refuse(
                    Code::ArrayKind,
                    full,
                    format!(
                        "`{source}` is an array and cannot be used as a scalar variable; index it with `{source}[e]`"
                    ),
                );
                (name, None)
            }
            PathTarget::Struct {
                name, type_name, ..
            } => {
                self.suppressed.insert(name.text.clone());
                self.refuse(
                    Code::StructKind,
                    full,
                    format!(
                        "`{source}` is a struct of type `{type_name}` and cannot be used as a scalar variable; access a field with `{source}.<field>`"
                    ),
                );
                (name, None)
            }
            PathTarget::Invalid(name) => (name, None),
        }
    }

    /// Read a place (`x`, `const`, or `s.f` / `s.a.b`) as an expression and its static type.
    pub(crate) fn read_place(&mut self, mut path: Vec<Name>) -> (Expr, ExprType) {
        if path.len() > 1 {
            let (name, ty) = self.expect_scalar_path(&path);
            let span = name.span;
            return (
                Expr {
                    kind: ExprKind::Var(name),
                    span,
                },
                ty.map_or(ExprType::Error, ExprType::Known),
            );
        }
        let base = path.pop().expect("non-empty place");
        if !self.open.iter().any(|o| o.source == base.text) && !self.is_param(&base.text) {
            if let Some(val) = self
                .structs
                .consts
                .get(&base.text)
                .and_then(crate::const_expr::ConstValue::word)
            {
                return (
                    Expr {
                        kind: ExprKind::Lit(val),
                        span: base.span,
                    },
                    ExprType::Literal(val),
                );
            }
            if self.structs.bad_consts.contains(&base.text) {
                return (
                    Expr {
                        kind: ExprKind::Lit(0),
                        span: base.span,
                    },
                    ExprType::Error,
                );
            }
        }
        let span = base.span;
        let (name, _, ty) = self.resolve_scalar(base);
        (
            Expr {
                kind: ExprKind::Var(name),
                span,
            },
            ty.map_or(ExprType::Error, ExprType::Known),
        )
    }

    /// Write target for a place (`x` or `s.f` / `s.a.b`) and its static type.
    pub(crate) fn write_place(&mut self, path: Vec<Name>) -> (Name, Option<ScalarType>) {
        self.word_place(path, true)
    }

    pub(crate) fn output_place(&mut self, path: Vec<Name>) -> (Name, Option<ScalarType>) {
        self.word_place(path, false)
    }

    fn word_place(&mut self, mut path: Vec<Name>, writes: bool) -> (Name, Option<ScalarType>) {
        if path.len() > 1 {
            return self.expect_scalar_path(&path);
        }
        let base = path.pop().expect("non-empty place");
        if !self.open.iter().any(|o| o.source == base.text)
            && !self.is_param(&base.text)
            && (self.structs.consts.contains_key(&base.text)
                || self.structs.bad_consts.contains(&base.text))
        {
            self.suppressed.insert(base.text.clone());
            self.refuse(
                Code::InvalidConst,
                base.span,
                if writes {
                    format!("`{}` is a const and cannot be modified", base.text)
                } else {
                    format!(
                        "out_commit requires a variable, but `{}` is a const",
                        base.text
                    )
                },
            );
            return (base, None);
        }
        let text = base.text.clone();
        let (name, index, ty) = self.resolve_scalar(base);
        if writes && index {
            self.refuse(
                Code::IndexWrite,
                name.span,
                format!("this statement writes `{text}`, the index of its `for` loop"),
            );
        }
        (name, ty)
    }

    /// An array place in an indexed array statement or contract (`a[e]`, `s.data[e]`, `s.hdr.tag[e]`).
    pub(crate) fn array_place(&mut self, mut path: Vec<Name>) -> (Name, Option<ScalarType>) {
        if path.len() > 1 {
            let source = path_text(&path);
            let full = path_span(&path);
            return match self.resolve_path(&path) {
                PathTarget::Array { name, elem_ty, .. } => (name, Some(elem_ty)),
                PathTarget::Scalar { name, .. } => {
                    self.refuse(
                        Code::ArrayKind,
                        full,
                        format!("`{source}` is a scalar variable, not an array"),
                    );
                    (name, None)
                }
                PathTarget::Struct { name, .. } => {
                    self.refuse(
                        Code::ArrayKind,
                        full,
                        format!("`{source}` is a struct, not an array"),
                    );
                    (name, None)
                }
                PathTarget::Invalid(name) => (name, None),
            };
        }
        self.record_path(&mut path);
        let a = path.pop().expect("non-empty place");
        if let Some(&(_, elem_ty)) = self.array_params.get(&a.text) {
            return (a, Some(elem_ty));
        }
        if let Some(&(_, elem_ty)) = self.arrays.get(&a.text) {
            return (a, Some(elem_ty));
        }
        if let Some(disp) = self.structs.field_display.get(&a.text).cloned() {
            self.refuse(
                Code::Undeclared,
                a.span,
                format!(
                    "array `{}` is not declared: it names a lowered struct field; access it via `{disp}` (R-BND)",
                    a.text
                ),
            );
            return (a, None);
        }
        let binding = self
            .arm_bindings
            .iter()
            .rev()
            .find(|(n, _, _)| n == &a.text)
            .map(|(_, arg, _)| {
                matches!(arg.kind, VarKind::GlobalStruct(_) | VarKind::StructParam(_))
            });
        let non_array = if binding == Some(false)
            || self.open.iter().any(|o| o.source == a.text)
            || self.scalar_params.contains_key(&a.text)
            || self.structs.scalar_vars.contains(&a.text)
        {
            Some("a scalar variable")
        } else if binding == Some(true)
            || self.struct_type_of(&a.text).is_some()
            || self.bad_struct_params.contains(&a.text)
            || self.structs.bad_vars.contains(&a.text)
        {
            Some("a struct")
        } else if self.structs.consts.contains_key(&a.text)
            || self.structs.bad_consts.contains(&a.text)
        {
            Some("a const")
        } else if self.structs.types.contains_key(&a.text)
            || self.structs.bad_types.contains(&a.text)
        {
            Some("a struct type")
        } else {
            None
        };
        match non_array {
            Some(what) => self.refuse(
                Code::ArrayKind,
                a.span,
                format!("`{}` is {what}, not an array", a.text),
            ),
            None => self.refuse(
                Code::Undeclared,
                a.span,
                format!("array `{}` is not declared (R-BND)", a.text),
            ),
        }
        (a, None)
    }

    /// A variable, array, struct, or nested field passed as a call argument.
    pub(crate) fn arg_place(&mut self, path: Vec<Name>) -> Arg {
        let mut arg = self.arg_place_inner(path);
        if let VarKind::GlobalArray(len, _) | VarKind::ArrayParam(len, _) = arg.kind {
            arg.dims = self.shape(&arg.name.text, len);
        }
        arg
    }

    fn arg_place_inner(&mut self, mut path: Vec<Name>) -> Arg {
        self.record_path(&mut path);
        if path.len() > 1 {
            let source = path_text(&path);
            return match self.resolve_path(&path) {
                PathTarget::Scalar { name, kind, .. }
                | PathTarget::Array { name, kind, .. }
                | PathTarget::Struct { name, kind, .. } => Arg {
                    borrow: crate::borrow::Borrow::Bare,
                    name,
                    source,
                    kind,
                    secret: Vec::new(),
                    indexed: None,
                    range: None,
                    dims: Vec::new(),
                },
                PathTarget::Invalid(name) => Arg {
                    borrow: crate::borrow::Borrow::Bare,
                    name,
                    source,
                    kind: VarKind::Invalid,
                    secret: Vec::new(),
                    indexed: None,
                    range: None,
                    dims: Vec::new(),
                },
            };
        }
        let base = path.pop().expect("non-empty place");
        let source = base.text.clone();
        if let Some((_, arg, _)) = self
            .arm_bindings
            .iter()
            .rev()
            .find(|(name, _, _)| name == &base.text)
        {
            let mut arg = arg.clone();
            arg.name.span = base.span;
            arg.source = source;
            return arg;
        }
        if let Some(o) = self.open.iter().rev().find(|o| o.source == base.text) {
            return Arg {
                borrow: crate::borrow::Borrow::Bare,
                name: Name {
                    text: o.slot.clone(),
                    span: base.span,
                },
                source,
                kind: VarKind::Local {
                    index: o.index,
                    ty: o.ty,
                },
                secret: Vec::new(),
                indexed: None,
                range: None,
                dims: Vec::new(),
            };
        }
        let kind = if let Some(&ty) = self.scalar_params.get(&base.text) {
            VarKind::Param(ty)
        } else if let Some(ty) = self.slice_elem(&base.text) {
            VarKind::SliceParam(ty)
        } else if let Some(&(len, elem_ty)) = self.array_params.get(&base.text) {
            VarKind::ArrayParam(len, elem_ty)
        } else if let Some(ty) = self.struct_params.get(&base.text) {
            VarKind::StructParam(ty.clone())
        } else if self.bad_struct_params.contains(&base.text) {
            VarKind::Invalid
        } else if self.structs.scalar_vars.contains(&base.text) {
            let ty = self
                .structs
                .scalar_types
                .get(&base.text)
                .copied()
                .unwrap_or_default();
            VarKind::Global(ty)
        } else if let Some(&(len, elem_ty)) = self.arrays.get(&base.text) {
            VarKind::GlobalArray(len, elem_ty)
        } else if self.structs.vars.contains(&base.text)
            && let Some(inst) = self.structs.instances.get(&base.text)
        {
            VarKind::GlobalStruct(inst.type_name.clone())
        } else if self.structs.bad_vars.contains(&base.text) {
            VarKind::Invalid
        } else if self.structs.consts.contains_key(&base.text)
            || self.structs.bad_consts.contains(&base.text)
        {
            self.refuse(
                Code::InvalidConst,
                base.span,
                format!(
                    "`{}` is a const and cannot be passed as a procedure argument",
                    base.text
                ),
            );
            VarKind::Invalid
        } else if self.structs.types.contains_key(&base.text)
            || self.structs.bad_types.contains(&base.text)
        {
            self.refuse(
                Code::StructKind,
                base.span,
                format!("`{}` is a struct type, not a variable", base.text),
            );
            VarKind::Invalid
        } else {
            self.free.push(base.clone());
            VarKind::Free
        };
        Arg {
            borrow: crate::borrow::Borrow::Bare,
            name: base,
            source,
            kind,
            secret: Vec::new(),
            indexed: None,
            range: None,
            dims: Vec::new(),
        }
    }

    /// Record raw `m[e]` mixed with declared `array`s.
    pub(crate) fn raw_memory_mix(&mut self, span: Span) {
        self.refuse(
            Code::RawMemoryMix,
            span,
            "raw memory access `m[...]` cannot be mixed with declared `array`s".to_string(),
        );
    }
}
