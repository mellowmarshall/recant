//! Argument kind checking and L2 disjoint-aliasing footprint computation for
//! scalar, array, and nested `struct` arguments ([`crate::structs`]).

use crate::arrays::{Param, ParamKind};
use crate::params::{Arg, VarKind};
use crate::structs::StructLayout;
use recant_ast::diag::{Code, Diagnostic};

impl StructLayout {
    /// Atomic store/array resource keys covered by `arg` for L2 disjoint
    /// aliasing (expanding nested structs to all leaf scalars and leaf arrays).
    pub(crate) fn arg_footprint(&self, arg: &Arg) -> Vec<String> {
        match &arg.kind {
            VarKind::Global(_)
            | VarKind::Param(_)
            | VarKind::Local { .. }
            | VarKind::GlobalArray(_, _)
            | VarKind::ArrayParam(_, _)
            | VarKind::SliceParam(_)
            | VarKind::GlobalField(_)
            | VarKind::ParamField(_) => vec![arg.name.text.clone()],
            VarKind::GlobalStruct(_) => self
                .instances
                .get(&arg.name.text)
                .map(|inst| {
                    inst.ordered_slots
                        .iter()
                        .chain(&inst.ordered_arrays)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default(),
            VarKind::StructParam(ty) => {
                if arg.name.text != arg.source
                    && let Some(inst) = self.instances.get(&arg.name.text)
                {
                    inst.ordered_slots
                        .iter()
                        .chain(&inst.ordered_arrays)
                        .cloned()
                        .collect()
                } else {
                    self.leaf_paths(ty)
                        .into_iter()
                        .map(|rel| format!("{}.{rel}", arg.name.text))
                        .collect()
                }
            }
            VarKind::Free | VarKind::Invalid => Vec::new(),
        }
    }
}

/// Check that `arg` matches `param`'s scalar/array/struct kind, array length,
/// or struct type. Returns `true` when the argument may proceed to
/// `IndexWrite` and L2 aliasing checks.
pub(crate) fn check_arg_kind(
    param: &Param,
    arg: &Arg,
    callee: &str,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    match (&param.kind, &arg.kind) {
        (_, VarKind::Free | VarKind::Invalid) => false,
        (ParamKind::Slice(want), _) => {
            crate::slice_check::arg_kind(param, *want, arg, callee, errors)
        }
        (_, VarKind::SliceParam(_)) => {
            crate::slice_check::not_slice(param, arg, callee, errors);
            false
        }
        _ if arg.range.is_some() => {
            crate::slice_check::not_slice(param, arg, callee, errors);
            false
        }
        (
            ParamKind::Scalar(want_ty),
            VarKind::Global(got_ty)
            | VarKind::Param(got_ty)
            | VarKind::Local { ty: got_ty, .. }
            | VarKind::GlobalField(got_ty)
            | VarKind::ParamField(got_ty),
        ) => {
            if want_ty == got_ty {
                true
            } else {
                errors.push(Diagnostic::new(
                    Code::TypeMismatch,
                    arg.name.span,
                    format!(
                        "argument `{}` has type `{}`, expected `{}` for parameter `{}` of `{callee}`",
                        arg.source,
                        got_ty.name(),
                        want_ty.name(),
                        param.name.text
                    ),
                ));
                false
            }
        }
        (ParamKind::Scalar(_), VarKind::GlobalArray(_, _) | VarKind::ArrayParam(_, _)) => {
            errors.push(Diagnostic::new(
                Code::ArrayKind,
                arg.name.span,
                format!(
                    "argument `{}` is an array, expected a scalar variable for parameter `{}` of `{callee}`",
                    arg.source, param.name.text
                ),
            ));
            false
        }
        (ParamKind::Scalar(_), VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)) => {
            errors.push(Diagnostic::new(
                Code::StructKind,
                arg.name.span,
                format!(
                    "argument `{}` is a struct of type `{ty}`, expected a scalar variable for parameter `{}` of `{callee}`",
                    arg.source, param.name.text
                ),
            ));
            false
        }
        (
            ParamKind::Array {
                len: want,
                elem_ty: want_ty,
                dims,
                ..
            },
            VarKind::GlobalArray(got, got_ty) | VarKind::ArrayParam(got, got_ty),
        ) => {
            if *want == 0 || *got == 0 {
                false
            } else if (dims.len() > 1 || arg.dims.len() > 1) && dims != &arg.dims {
                errors.push(Diagnostic::new(
                    Code::ArraySize,
                    arg.name.span,
                    format!(
                        "argument {} has shape {:?}, expected {:?} for parameter {} of {callee}",
                        arg.source, arg.dims, dims, param.name.text
                    ),
                ));
                false
            } else if want != got {
                errors.push(Diagnostic::new(
                    Code::ArraySize,
                    arg.name.span,
                    format!(
                        "argument `{}` has length {got}, expected `{}` for parameter `{}` of `{callee}`",
                        arg.source,
                        want_ty.array_desc(*want),
                        param.name.text
                    ),
                ));
                false
            } else if want_ty != got_ty {
                errors.push(Diagnostic::new(
                    Code::TypeMismatch,
                    arg.name.span,
                    format!(
                        "argument `{}` has type `{}`, expected `{}` for parameter `{}` of `{callee}`",
                        arg.source,
                        got_ty.array_desc(*got),
                        want_ty.array_desc(*want),
                        param.name.text
                    ),
                ));
                false
            } else {
                true
            }
        }
        (
            ParamKind::Array {
                len: want,
                elem_ty: want_ty,
                ..
            },
            VarKind::Global(_)
            | VarKind::Param(_)
            | VarKind::Local { .. }
            | VarKind::GlobalField(_)
            | VarKind::ParamField(_),
        ) => {
            if *want != 0 {
                errors.push(Diagnostic::new(
                    Code::ArrayKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a scalar variable, expected `{}` for parameter `{}` of `{callee}`",
                        arg.source,
                        want_ty.array_desc(*want),
                        param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Array {
                len: want,
                elem_ty: want_ty,
                ..
            },
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty),
        ) => {
            if *want != 0 {
                errors.push(Diagnostic::new(
                    Code::ArrayKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a struct of type `{ty}`, expected `{}` for parameter `{}` of `{callee}`",
                        arg.source,
                        want_ty.array_desc(*want),
                        param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Struct {
                type_name: want,
                valid_type,
                ..
            },
            VarKind::GlobalStruct(got) | VarKind::StructParam(got),
        ) => {
            if !valid_type {
                false
            } else if want == got {
                true
            } else {
                errors.push(Diagnostic::new(
                    match (crate::record_arrays::parts(got), crate::record_arrays::parts(want)) {
                        (Some((a, _)), Some((b, _))) if a == b => Code::ArraySize,
                        _ => Code::StructKind,
                    },
                    arg.name.span,
                    format!(
                        "argument `{}` has type `struct {got}`, expected `struct {want}` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
                false
            }
        }
        (
            ParamKind::Struct {
                type_name: want,
                valid_type,
                ..
            },
            VarKind::GlobalArray(_, _) | VarKind::ArrayParam(_, _),
        ) => {
            if *valid_type {
                errors.push(Diagnostic::new(
                    Code::StructKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is an array, expected `struct {want}` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Struct {
                type_name: want,
                valid_type,
                ..
            },
            VarKind::Global(_)
            | VarKind::Param(_)
            | VarKind::Local { .. }
            | VarKind::GlobalField(_)
            | VarKind::ParamField(_),
        ) => {
            if *valid_type {
                errors.push(Diagnostic::new(
                    Code::StructKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a scalar variable, expected `struct {want}` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
    }
}
