//! Dotted struct field path resolution (`a.b.c`) on [`crate::scoped::Locals`].

use crate::ast::Name;
use crate::diag::Code;
use crate::params::VarKind;
use crate::scoped::Locals;
use crate::span::Span;
use crate::structs::FieldKind;

/// Result of resolving a dotted struct field path `base.f1.f2...`.
pub(crate) enum PathTarget {
    Scalar {
        name: Name,
        kind: VarKind,
    },
    Array {
        name: Name,
        kind: VarKind,
    },
    Struct {
        name: Name,
        type_name: String,
        kind: VarKind,
    },
    Invalid(Name),
}

pub(crate) fn path_span(path: &[Name]) -> Span {
    let first = path.first().map_or(Span::default(), |n| n.span);
    let last = path.last().map_or(first, |n| n.span);
    first.to(last)
}

pub(crate) fn path_text(path: &[Name]) -> String {
    path.iter()
        .map(|n| n.text.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

impl Locals {
    pub(crate) fn resolve_path(&mut self, path: &[Name]) -> PathTarget {
        let full = path_span(path);
        let key = path_text(path);
        let invalid = Name {
            text: key.clone(),
            span: full,
        };
        let base = &path[0];
        let rest = &path[1..];

        let (is_param, mut cur_ty) = if self.open.iter().any(|o| o.source == base.text) {
            self.suppressed.insert(key);
            self.refuse(
                Code::StructKind,
                base.span,
                format!("`{}` is a scalar variable, not a struct", base.text),
            );
            return PathTarget::Invalid(invalid);
        } else if let Some(ty) = self.struct_params.get(&base.text).cloned() {
            (true, ty)
        } else if self.bad_struct_params.contains(&base.text)
            || self.structs.bad_vars.contains(&base.text)
        {
            self.suppressed.insert(key);
            return PathTarget::Invalid(invalid);
        } else if let Some(what) = self.non_struct_base(&base.text) {
            self.suppressed.insert(key);
            self.refuse(
                Code::StructKind,
                base.span,
                format!("`{}` is {what}, not a struct", base.text),
            );
            return PathTarget::Invalid(invalid);
        } else if self.structs.vars.contains(&base.text)
            && let Some(inst) = self.structs.instances.get(&base.text)
        {
            (false, inst.type_name.clone())
        } else {
            self.suppressed.insert(key);
            self.refuse(
                Code::Undeclared,
                base.span,
                format!("variable `{}` is not declared (R-BND)", base.text),
            );
            return PathTarget::Invalid(invalid);
        };

        let mut rel = String::new();
        for (i, seg) in rest.iter().enumerate() {
            let field = self
                .structs
                .types
                .get(&cur_ty)
                .and_then(|d| d.fields.iter().find(|f| f.name == seg.text))
                .cloned();
            let Some(field) = field else {
                self.suppressed.insert(key);
                self.refuse(
                    Code::UnknownField,
                    seg.span,
                    format!("struct `{cur_ty}` has no field `{}`", seg.text),
                );
                return PathTarget::Invalid(invalid);
            };
            if !rel.is_empty() {
                rel.push('.');
            }
            rel.push_str(&seg.text);
            let is_last = i + 1 == rest.len();
            if !is_last {
                match field.kind {
                    FieldKind::Struct { type_name } => {
                        cur_ty = type_name;
                        continue;
                    }
                    FieldKind::Scalar => {
                        let prefix = path_text(&path[..=i + 1]);
                        self.suppressed.insert(key);
                        self.refuse(
                            Code::StructKind,
                            base.span.to(seg.span),
                            format!("`{prefix}` is a scalar field, not a struct"),
                        );
                        return PathTarget::Invalid(invalid);
                    }
                    FieldKind::Array { .. } => {
                        let prefix = path_text(&path[..=i + 1]);
                        self.suppressed.insert(key);
                        self.refuse(
                            Code::StructKind,
                            base.span.to(seg.span),
                            format!("`{prefix}` is an array field, not a struct"),
                        );
                        return PathTarget::Invalid(invalid);
                    }
                    FieldKind::Invalid => {
                        self.suppressed.insert(key);
                        return PathTarget::Invalid(invalid);
                    }
                }
            }

            return match field.kind {
                FieldKind::Scalar => {
                    if is_param {
                        PathTarget::Scalar {
                            name: invalid,
                            kind: VarKind::ParamField,
                        }
                    } else if let Some(slot) = self
                        .structs
                        .instances
                        .get(&base.text)
                        .and_then(|inst| inst.scalars.get(&rel))
                    {
                        PathTarget::Scalar {
                            name: Name {
                                text: slot.clone(),
                                span: full,
                            },
                            kind: VarKind::GlobalField,
                        }
                    } else {
                        self.suppressed.insert(key);
                        PathTarget::Invalid(invalid)
                    }
                }
                FieldKind::Array { len } => {
                    if is_param {
                        PathTarget::Array {
                            name: invalid,
                            kind: VarKind::ArrayParam(len),
                        }
                    } else if let Some((arr_key, arr_len)) = self
                        .structs
                        .instances
                        .get(&base.text)
                        .and_then(|inst| inst.arrays.get(&rel))
                    {
                        PathTarget::Array {
                            name: Name {
                                text: arr_key.clone(),
                                span: full,
                            },
                            kind: VarKind::GlobalArray(*arr_len),
                        }
                    } else {
                        self.suppressed.insert(key);
                        PathTarget::Invalid(invalid)
                    }
                }
                FieldKind::Struct { type_name } => {
                    if is_param {
                        PathTarget::Struct {
                            name: invalid,
                            type_name: type_name.clone(),
                            kind: VarKind::StructParam(type_name),
                        }
                    } else if let Some(sub_key) = self
                        .structs
                        .instances
                        .get(&base.text)
                        .and_then(|inst| inst.sub_structs.get(&rel))
                    {
                        PathTarget::Struct {
                            name: Name {
                                text: sub_key.clone(),
                                span: full,
                            },
                            type_name: type_name.clone(),
                            kind: VarKind::GlobalStruct(type_name),
                        }
                    } else {
                        self.suppressed.insert(key);
                        PathTarget::Invalid(invalid)
                    }
                }
                FieldKind::Invalid => {
                    self.suppressed.insert(key);
                    PathTarget::Invalid(invalid)
                }
            };
        }
        self.suppressed.insert(key);
        PathTarget::Invalid(invalid)
    }

    fn non_struct_base(&self, name: &str) -> Option<&'static str> {
        if self.scalar_params.contains(name) || self.structs.scalar_vars.contains(name) {
            Some("a scalar variable")
        } else if self.array_params.contains_key(name) || self.arrays.contains_key(name) {
            Some("an array")
        } else if self.structs.consts.contains_key(name) || self.structs.bad_consts.contains(name) {
            Some("a const")
        } else if self.structs.types.contains_key(name) || self.structs.bad_types.contains(name) {
            Some("a struct type")
        } else {
            None
        }
    }
}
