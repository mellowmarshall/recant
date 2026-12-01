//! Argument kind checking and L2 disjoint-aliasing footprint computation for
//! scalar, array, and nested `struct` arguments ([`crate::structs`]).

use crate::arrays::{Param, ParamKind};
use crate::diag::{Code, Diagnostic};
use crate::params::{Arg, VarKind};
use crate::structs::StructLayout;

impl StructLayout {
    /// Atomic store/array resource keys covered by `arg` for L2 disjoint
    /// aliasing (expanding nested structs to all leaf scalars and leaf arrays).
    pub(crate) fn arg_footprint(&self, arg: &Arg) -> Vec<String> {
        match &arg.kind {
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalArray(_)
            | VarKind::ArrayParam(_)
            | VarKind::GlobalField
            | VarKind::ParamField => vec![arg.name.text.clone()],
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
            VarKind::StructParam(ty) => self
                .leaf_paths(ty)
                .into_iter()
                .map(|rel| format!("{}.{rel}", arg.name.text))
                .collect(),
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
        (
            ParamKind::Scalar,
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalField
            | VarKind::ParamField,
        ) => true,
        (ParamKind::Scalar, VarKind::GlobalArray(_) | VarKind::ArrayParam(_)) => {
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
        (ParamKind::Scalar, VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)) => {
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
            ParamKind::Array { len: want, .. },
            VarKind::GlobalArray(got) | VarKind::ArrayParam(got),
        ) => {
            if want == got {
                true
            } else if *want == 0 || *got == 0 {
                false
            } else {
                errors.push(Diagnostic::new(
                    Code::ArraySize,
                    arg.name.span,
                    format!(
                        "argument `{}` has length {got}, expected `array[{want}]` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
                false
            }
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalField
            | VarKind::ParamField,
        ) => {
            if *want != 0 {
                errors.push(Diagnostic::new(
                    Code::ArrayKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a scalar variable, expected `array[{want}]` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
            }
            false
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty),
        ) => {
            if *want != 0 {
                errors.push(Diagnostic::new(
                    Code::ArrayKind,
                    arg.name.span,
                    format!(
                        "argument `{}` is a struct of type `{ty}`, expected `array[{want}]` for parameter `{}` of `{callee}`",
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
            VarKind::GlobalStruct(got) | VarKind::StructParam(got),
        ) => {
            if !valid_type {
                false
            } else if want == got {
                true
            } else {
                errors.push(Diagnostic::new(
                    Code::StructKind,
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
            VarKind::GlobalArray(_) | VarKind::ArrayParam(_),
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
            VarKind::Global
            | VarKind::Param
            | VarKind::Local { .. }
            | VarKind::GlobalField
            | VarKind::ParamField,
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
