//! Place, scalar, array, `const`, and `struct` field resolution on
//! [`crate::scoped::Locals`].

use crate::ast::{Expr, ExprKind, Name};
use crate::diag::Code;
use crate::params::{Arg, VarKind};
use crate::scoped::Locals;
use crate::span::Span;

impl Locals {
    fn struct_type_of(&self, name: &str) -> Option<&str> {
        self.struct_params
            .get(name)
            .map(String::as_str)
            .or_else(|| self.structs.vars.get(name).map(|sv| sv.type_name.as_str()))
    }

    fn resolve_scalar(&mut self, x: Name) -> (Name, bool) {
        if let Some(o) = self.open.iter().rev().find(|o| o.source == x.text) {
            let name = Name {
                text: o.slot.clone(),
                span: x.span,
            };
            return (name, o.index);
        }
        if self.scalar_params.contains(&x.text) || self.structs.scalar_vars.contains(&x.text) {
            return (x, false);
        }
        if self.array_params.contains_key(&x.text) || self.arrays.contains_key(&x.text) {
            self.suppressed.insert(x.text.clone());
            self.refuse(
                Code::ArrayKind,
                x.span,
                format!(
                    "`{}` is an array and cannot be used as a scalar variable; index it with `{}[e]`",
                    x.text, x.text
                ),
            );
            return (x, false);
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
            return (x, false);
        }
        if self.bad_struct_params.contains(&x.text) || self.structs.bad_vars.contains(&x.text) {
            self.suppressed.insert(x.text.clone());
            return (x, false);
        }
        if self.structs.types.contains_key(&x.text) {
            self.suppressed.insert(x.text.clone());
            self.refuse(
                Code::StructKind,
                x.span,
                format!("`{}` is a struct type, not a scalar variable", x.text),
            );
            return (x, false);
        }
        self.free.push(x.clone());
        (x, false)
    }

    fn resolve_field(&mut self, base: Name, field: Name) -> (Name, Option<VarKind>) {
        let full = base.span.to(field.span);
        let key = format!("{}.{}", base.text, field.text);
        let invalid = Name {
            text: key.clone(),
            span: full,
        };
        if self.open.iter().any(|o| o.source == base.text) {
            self.suppressed.insert(key);
            self.refuse(
                Code::StructKind,
                base.span,
                format!("`{}` is a scalar variable, not a struct", base.text),
            );
            return (invalid, None);
        }
        if let Some(ty) = self.struct_params.get(&base.text).cloned() {
            if self
                .structs
                .types
                .get(&ty)
                .is_some_and(|d| d.fields.contains(&field.text))
            {
                return (invalid, Some(VarKind::ParamField));
            }
            self.suppressed.insert(key);
            self.refuse(
                Code::UnknownField,
                field.span,
                format!("struct `{ty}` has no field `{}`", field.text),
            );
            return (invalid, None);
        }
        if self.bad_struct_params.contains(&base.text) {
            self.suppressed.insert(key);
            return (invalid, None);
        }
        if let Some(what) = if self.scalar_params.contains(&base.text) {
            Some("a scalar variable")
        } else if self.array_params.contains_key(&base.text) {
            Some("an array")
        } else {
            None
        } {
            self.suppressed.insert(key);
            self.refuse(
                Code::StructKind,
                base.span,
                format!("`{}` is {what}, not a struct", base.text),
            );
            return (invalid, None);
        }
        if self.structs.bad_vars.contains(&base.text) {
            self.suppressed.insert(key);
            return (invalid, None);
        }
        if let Some(sv) = self.structs.vars.get(&base.text) {
            if let Some(slot) = sv.fields.get(&field.text) {
                return (
                    Name {
                        text: slot.clone(),
                        span: full,
                    },
                    Some(VarKind::GlobalField),
                );
            }
            let ty = sv.type_name.clone();
            self.suppressed.insert(key);
            self.refuse(
                Code::UnknownField,
                field.span,
                format!("struct `{ty}` has no field `{}`", field.text),
            );
            return (invalid, None);
        }
        self.suppressed.insert(key);
        let non_struct = if self.structs.scalar_vars.contains(&base.text) {
            Some("a scalar variable")
        } else if self.arrays.contains_key(&base.text) {
            Some("an array")
        } else if self.structs.consts.contains_key(&base.text)
            || self.structs.bad_consts.contains(&base.text)
        {
            Some("a const")
        } else if self.structs.types.contains_key(&base.text) {
            Some("a struct type")
        } else {
            None
        };
        match non_struct {
            Some(what) => self.refuse(
                Code::StructKind,
                base.span,
                format!("`{}` is {what}, not a struct", base.text),
            ),
            None => self.refuse(
                Code::Undeclared,
                base.span,
                format!("variable `{}` is not declared (R-BND)", base.text),
            ),
        }
        (invalid, None)
    }

    /// Read a place (`x`, `const`, or `s.f`) as an expression.
    pub(crate) fn read_place(&mut self, base: Name, field: Option<Name>) -> Expr {
        if let Some(f) = field {
            let (name, _) = self.resolve_field(base, f);
            let span = name.span;
            return Expr {
                kind: ExprKind::Var(name),
                span,
            };
        }
        if !self.open.iter().any(|o| o.source == base.text) && !self.is_param(&base.text) {
            if let Some(&val) = self.structs.consts.get(&base.text) {
                return Expr {
                    kind: ExprKind::Lit(val),
                    span: base.span,
                };
            }
            if self.structs.bad_consts.contains(&base.text) {
                return Expr {
                    kind: ExprKind::Lit(0),
                    span: base.span,
                };
            }
        }
        let span = base.span;
        let (name, _) = self.resolve_scalar(base);
        Expr {
            kind: ExprKind::Var(name),
            span,
        }
    }

    /// Write target for a place (`x` or `s.f`).
    pub(crate) fn write_place(&mut self, base: Name, field: Option<Name>) -> Name {
        if let Some(f) = field {
            return self.resolve_field(base, f).0;
        }
        if !self.open.iter().any(|o| o.source == base.text)
            && !self.is_param(&base.text)
            && (self.structs.consts.contains_key(&base.text)
                || self.structs.bad_consts.contains(&base.text))
        {
            self.suppressed.insert(base.text.clone());
            self.refuse(
                Code::InvalidConst,
                base.span,
                format!("`{}` is a const and cannot be modified", base.text),
            );
            return base;
        }
        let text = base.text.clone();
        let (name, index) = self.resolve_scalar(base);
        if index {
            self.refuse(
                Code::IndexWrite,
                name.span,
                format!("this statement writes `{text}`, the index of its `for` loop"),
            );
        }
        name
    }

    /// An array name in an indexed array statement (`a[e]`).
    pub(crate) fn array(&mut self, a: Name) -> Name {
        if self.array_params.contains_key(&a.text) || self.arrays.contains_key(&a.text) {
            return a;
        }
        let non_array = if self.open.iter().any(|o| o.source == a.text)
            || self.scalar_params.contains(&a.text)
            || self.structs.scalar_vars.contains(&a.text)
        {
            Some("a scalar variable")
        } else if self.struct_type_of(&a.text).is_some()
            || self.bad_struct_params.contains(&a.text)
            || self.structs.bad_vars.contains(&a.text)
        {
            Some("a struct")
        } else if self.structs.consts.contains_key(&a.text)
            || self.structs.bad_consts.contains(&a.text)
        {
            Some("a const")
        } else if self.structs.types.contains_key(&a.text) {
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
        a
    }

    /// A variable, array, struct, or struct field passed as a call argument.
    pub(crate) fn arg_place(&mut self, base: Name, field: Option<Name>) -> Arg {
        if let Some(f) = field {
            let source = format!("{}.{}", base.text, f.text);
            let (name, ok_kind) = self.resolve_field(base, f);
            return Arg {
                name,
                source,
                kind: ok_kind.unwrap_or(VarKind::Invalid),
            };
        }
        let source = base.text.clone();
        if let Some(o) = self.open.iter().rev().find(|o| o.source == base.text) {
            return Arg {
                name: Name {
                    text: o.slot.clone(),
                    span: base.span,
                },
                source,
                kind: VarKind::Local { index: o.index },
            };
        }
        let kind = if self.scalar_params.contains(&base.text) {
            VarKind::Param
        } else if let Some(&len) = self.array_params.get(&base.text) {
            VarKind::ArrayParam(len)
        } else if let Some(ty) = self.struct_params.get(&base.text) {
            VarKind::StructParam(ty.clone())
        } else if self.bad_struct_params.contains(&base.text) {
            VarKind::Invalid
        } else if self.structs.scalar_vars.contains(&base.text) {
            VarKind::Global
        } else if let Some(&len) = self.arrays.get(&base.text) {
            VarKind::GlobalArray(len)
        } else if let Some(sv) = self.structs.vars.get(&base.text) {
            VarKind::GlobalStruct(sv.type_name.clone())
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
        } else if self.structs.types.contains_key(&base.text) {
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
            name: base,
            source,
            kind,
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
