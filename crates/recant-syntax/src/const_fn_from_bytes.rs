//! The integer byte-order constructors `T::from_le_bytes(bytes)` and
//! `T::from_be_bytes(bytes)` of a constant expression (issue #1438): the
//! inverse of `.to_le_bytes()` and `.to_be_bytes()`. `bytes` is a `[u8; W/8]`
//! array, an array literal of untyped integers in `0..=255`, or a byte string
//! of `W/8` bytes, where `W` is the width of the integer type `T`.

use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::ExprType;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

const SCALARS: [ScalarType; 9] = [
    ScalarType::Bool,
    ScalarType::I8,
    ScalarType::U8,
    ScalarType::I16,
    ScalarType::U16,
    ScalarType::I32,
    ScalarType::U32,
    ScalarType::I64,
    ScalarType::U64,
];

/// The call name of the associated function `function` of the scalar type `ty`.
pub(crate) fn call_name(ty: ScalarType, function: &Name) -> Name {
    Name {
        text: format!("{}::{}", ty.name(), function.text),
        span: function.span,
    }
}

/// Whether `name` is a call of an associated function of a scalar type.
pub(crate) fn is_call(name: &Name) -> bool {
    target(name).is_some()
}

fn target(name: &Name) -> Option<(ScalarType, &str)> {
    let (owner, function) = name.text.split_once("::")?;
    let ty = SCALARS.into_iter().find(|ty| ty.name() == owner)?;
    Some((ty, function))
}

struct Constructor {
    ty: ScalarType,
    big_endian: bool,
    bytes: usize,
}

fn constructor(name: &Name, const_args: bool, found: usize) -> Result<Constructor, Diagnostic> {
    let call = &name.text;
    let (ty, function) =
        target(name).ok_or_else(|| invalid(name.span, "expected a scalar associated function"))?;
    let big_endian = match function {
        "from_le_bytes" => false,
        "from_be_bytes" => true,
        _ => {
            return Err(invalid(
                name.span,
                format!(
                    "unknown scalar associated function `{call}`; expected from_le_bytes or from_be_bytes"
                ),
            ));
        }
    };
    let width = match ty {
        ScalarType::Bool | ScalarType::Word => None,
        ty => ty.width(),
    };
    let Some(width) = width else {
        return Err(invalid(
            name.span,
            format!(
                "`{call}` requires an integer scalar type, not {}",
                ty.name()
            ),
        ));
    };
    if const_args {
        return Err(invalid(
            name.span,
            format!("`{call}` takes no const arguments"),
        ));
    }
    if found != 1 {
        return Err(invalid(
            name.span,
            format!("`{call}` expects 1 argument, found {found}"),
        ));
    }
    Ok(Constructor {
        ty,
        big_endian,
        bytes: (width / 8) as usize,
    })
}

fn not_bytes(span: Span, call: &str, bytes: usize) -> Diagnostic {
    invalid(
        span,
        format!("`{call}` requires a [u8; {bytes}] array or a {bytes}-byte byte string"),
    )
}

fn length(span: Span, call: &str, bytes: usize, found: usize) -> Result<(), Diagnostic> {
    if found == bytes {
        return Ok(());
    }
    Err(invalid(
        span,
        format!("`{call}` expects {bytes} byte(s), found {found}"),
    ))
}

fn untyped(value: &ConstValue) -> bool {
    matches!(
        value,
        ConstValue::Integer(_)
            | ConstValue::Word(_)
            | ConstValue::Wide(_)
            | ConstValue::Scalar(ScalarType::Word, _)
    )
}

fn byte_shaped(value: &ConstValue) -> bool {
    untyped(value) || matches!(value, ConstValue::Scalar(ScalarType::U8, _))
}

pub(crate) fn check(
    name: &Name,
    const_args: bool,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let Constructor { ty, bytes, .. } = constructor(name, const_args, args.len())?;
    let (span, call) = (name.span, name.text.as_str());
    match &args[0] {
        ExprType::Unknown | ExprType::Bytes => {}
        ExprType::Aggregate(ConstValue::Array(ScalarType::U8, _, dims)) if dims.len() == 1 => {
            length(span, call, bytes, dims[0] as usize)?;
        }
        ExprType::Aggregate(ConstValue::RecordArray(items)) if items.iter().all(byte_shaped) => {
            length(span, call, bytes, items.len())?;
        }
        ExprType::Aggregate(ConstValue::SymbolicArray(element, _)) if byte_shaped(element) => {}
        _ => return Err(not_bytes(span, call, bytes)),
    }
    Ok(ExprType::Scalar(ty))
}

fn byte(value: &ConstValue, span: Span, call: &str, bytes: usize) -> Result<u8, Diagnostic> {
    if let ConstValue::Scalar(ScalarType::U8, bits) = value {
        return Ok(*bits as u8);
    }
    if !untyped(value) {
        return Err(not_bytes(span, call, bytes));
    }
    let number = crate::const_fn_scalar::integer(value, span)?;
    u8::try_from(number).map_err(|_| {
        invalid(
            span,
            format!("`{call}` byte {number} is outside the u8 range 0..=255"),
        )
    })
}

pub(crate) fn eval(
    name: &Name,
    const_args: bool,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let Constructor {
        ty,
        big_endian,
        bytes,
    } = constructor(name, const_args, values.len())?;
    let (span, call) = (name.span, name.text.as_str());
    let mut found = match &values[0] {
        ConstValue::Bytes(found) => found.to_vec(),
        ConstValue::Array(ScalarType::U8, words, dims) if dims.len() == 1 => {
            words.iter().map(|word| *word as u8).collect()
        }
        ConstValue::RecordArray(items) => items
            .iter()
            .map(|item| byte(item, span, call, bytes))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(not_bytes(span, call, bytes)),
    };
    length(span, call, bytes, found.len())?;
    if big_endian {
        found.reverse();
    }
    let mut word = [0; 8];
    word[..bytes].copy_from_slice(&found);
    Ok(crate::const_fn_builtins::value(
        Some(ty),
        bytes as u32 * 8,
        u64::from_le_bytes(word),
    ))
}
