use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_check::ExprType;
use crate::const_fn_generic_types::Length;
use crate::const_fn_scalar::{integer, parts};
use crate::const_fn_types::expect_scalar;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn applies(receiver: &ExprType) -> bool {
    !matches!(
        receiver,
        ExprType::Tag(_) | ExprType::Aggregate(ConstValue::Record(..))
    )
}

pub(crate) fn applies_value(receiver: &ConstValue) -> bool {
    !matches!(receiver, ConstValue::Tag(..) | ConstValue::Record(..))
}

fn arity(method: &str) -> Option<usize> {
    Some(match method {
        "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros" | "reverse_bits"
        | "swap_bytes" | "abs" | "len" | "is_power_of_two" | "next_power_of_two" | "ilog2"
        | "signum" | "first" | "last" | "reverse" | "sum" | "slice" | "take" | "chunks"
        | "windows" | "flatten" | "enumerate" | "to_le_bytes" | "to_be_bytes" | "sort"
        | "is_sorted" | "product" | "repeat" | "skip" | "split_at" | "split_first"
        | "split_last" | "transpose" => 0,
        "rotate_left" | "rotate_right" | "min" | "max" | "pow" | "abs_diff" | "contains"
        | "count" | "starts_with" | "ends_with" | "concat" | "zip" => 1,
        "clamp" => 2,
        _ => {
            return crate::const_fn_int_math::arity(method)
                .or_else(|| crate::const_fn_int_exact::arity(method))
                .or_else(|| crate::const_fn_int_overflow::arity(method))
                .or_else(|| crate::const_fn_int_signed::arity(method))
                .or_else(|| crate::const_fn_int_shifts::arity(method))
                .or_else(|| crate::const_fn_int_widening::arity(method))
                .or_else(|| crate::const_fn_int_sign_cast::arity(method))
                .or_else(|| crate::const_fn_int_pow_div::arity(method))
                .or_else(|| crate::const_fn_seq_ascii::arity(method));
        }
    })
}

fn method<'a>(
    name: &'a Name,
    const_args: Option<&[Length]>,
    extra: usize,
    sequence: Option<bool>,
) -> Result<&'a str, Diagnostic> {
    let method = name.text.trim_start_matches('.');
    let consts = crate::const_fn_array_combinators::const_arity(method);
    if const_args.is_some() && consts == 0 {
        return Err(invalid(
            name.span,
            format!("built-in method `.{method}` takes no const arguments"),
        ));
    }
    let found = const_args.map_or(0, <[Length]>::len);
    if found != consts {
        return Err(invalid(
            name.span,
            format!(
                "built-in method `.{method}` expects {consts} const argument(s), found {found}"
            ),
        ));
    }
    let expected = arity(method).ok_or_else(|| {
        invalid(
            name.span,
            format!("unknown built-in const method `.{method}`"),
        )
    })?;
    let expected = match (method, sequence) {
        ("min" | "max", Some(true)) => 0,
        ("min" | "max", None) if extra == 0 => 0,
        _ => expected,
    };
    if extra != expected {
        return Err(invalid(
            name.span,
            format!("built-in method `.{method}` expects {expected} argument(s), found {extra}"),
        ));
    }
    Ok(method)
}

fn counting(method: &str) -> bool {
    matches!(
        method,
        "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros"
    )
}

fn ordering(method: &str) -> bool {
    matches!(method, "min" | "max" | "clamp" | "abs_diff")
}

fn unsigned_only(method: &str) -> bool {
    matches!(method, "is_power_of_two" | "next_power_of_two" | "ilog2")
}

pub(crate) fn not_unsigned(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires an unsigned u8, u16, u32, or u64 receiver"),
    )
}

pub(crate) fn unsigned(t: ScalarType) -> ScalarType {
    match t {
        ScalarType::I8 => ScalarType::U8,
        ScalarType::I16 => ScalarType::U16,
        ScalarType::I32 => ScalarType::U32,
        ScalarType::I64 => ScalarType::U64,
        other => other,
    }
}

pub(crate) fn bool_receiver(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("built-in method `.{method}` requires an integer receiver, not bool"),
    )
}

pub(crate) fn not_signed(span: Span, method: &str) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a signed i8, i16, i32, or i64 receiver"),
    )
}

pub(crate) fn check(
    name: &Name,
    const_args: Option<&[Length]>,
    receiver: &ExprType,
    args: &[ExprType],
) -> Result<ExprType, Diagnostic> {
    let span = name.span;
    let sequence = crate::const_fn_array_order::is_sequence(receiver);
    let shape = (*receiver != ExprType::Unknown).then_some(sequence);
    let method = method(name, const_args, args.len(), shape)?;
    if matches!(method, "to_le_bytes" | "to_be_bytes") {
        return crate::const_fn_int_builtins::bytes_type(span, method, receiver);
    }
    if crate::const_fn_array_order::claims(method, sequence) {
        return crate::const_fn_array_order::check(span, method, receiver, args);
    }
    if crate::const_fn_array_combinators::is_combinator(method) {
        return crate::const_fn_array_combinator_types::check(
            span,
            method,
            receiver,
            const_args.unwrap_or_default(),
            args,
        );
    }
    if method == "len" {
        return match receiver {
            ExprType::Aggregate(
                ConstValue::Array(..) | ConstValue::RecordArray(_) | ConstValue::SymbolicArray(..),
            )
            | ExprType::Bytes
            | ExprType::Unknown => Ok(ExprType::Scalar(ScalarType::U32)),
            _ => Err(invalid(
                span,
                "`.len()` requires a constant array or byte string receiver",
            )),
        };
    }
    if crate::const_fn_array_builtins::is_array_method(method) {
        return crate::const_fn_array_builtins::check(span, method, receiver, args);
    }
    if crate::const_fn_int_math::arity(method).is_some() {
        return crate::const_fn_int_math::check(span, method, receiver, args);
    }
    if crate::const_fn_int_exact::arity(method).is_some() {
        return crate::const_fn_int_exact::check(span, method, receiver, args);
    }
    if crate::const_fn_int_overflow::arity(method).is_some() {
        return crate::const_fn_int_overflow::check(span, method, receiver, args);
    }
    if crate::const_fn_int_signed::arity(method).is_some() {
        return crate::const_fn_int_signed::check(span, method, receiver, args);
    }
    if crate::const_fn_int_shifts::arity(method).is_some() {
        return crate::const_fn_int_shifts::check(span, method, receiver, args);
    }
    if crate::const_fn_int_widening::arity(method).is_some() {
        return crate::const_fn_int_widening::check(span, method, receiver, args);
    }
    if crate::const_fn_int_sign_cast::arity(method).is_some() {
        return crate::const_fn_int_sign_cast::check(span, method, receiver);
    }
    if crate::const_fn_int_pow_div::arity(method).is_some() {
        return crate::const_fn_int_pow_div::check(span, method, receiver, args);
    }
    if crate::const_fn_seq_ascii::arity(method).is_some() {
        return crate::const_fn_seq_ascii::check(span, method, receiver, args);
    }
    let mut ty = scalar_receiver(span, method, receiver)?;
    if unsigned_only(method) && ty.is_some_and(|t| !t.is_unsigned()) {
        return Err(not_unsigned(span, method));
    }
    if counting(method) || method == "ilog2" {
        return Ok(ExprType::Scalar(ScalarType::U32));
    }
    if method == "is_power_of_two" {
        return Ok(ExprType::Scalar(ScalarType::Bool));
    }
    if *receiver == ExprType::Unknown {
        return Ok(ExprType::Unknown);
    }
    match method {
        "rotate_left" | "rotate_right" | "pow" => {
            expect_scalar(ScalarType::U32, &args[0], span)?;
        }
        "abs" | "signum" if !ty.is_some_and(ScalarType::is_signed) => {
            return Err(not_signed(span, method));
        }
        _ if ordering(method) => ty = unify(span, method, ty, args)?,
        _ => {}
    }
    if method == "abs_diff" {
        ty = ty.map(unsigned);
    }
    Ok(ty.map_or(ExprType::UntypedInt, ExprType::Scalar))
}

pub(crate) fn scalar_receiver(
    span: Span,
    method: &str,
    receiver: &ExprType,
) -> Result<Option<ScalarType>, Diagnostic> {
    match receiver {
        ExprType::Scalar(ScalarType::Bool) => Err(bool_receiver(span, method)),
        ExprType::Scalar(t) => Ok(Some(*t)),
        ExprType::UntypedInt | ExprType::Unknown => Ok(None),
        _ => Err(invalid(
            span,
            format!("built-in method `.{method}` requires an integer scalar receiver"),
        )),
    }
}

pub(crate) fn unify(
    span: Span,
    method: &str,
    mut ty: Option<ScalarType>,
    args: &[ExprType],
) -> Result<Option<ScalarType>, Diagnostic> {
    for arg in args {
        match (arg, ty) {
            (ExprType::Scalar(ScalarType::Bool), _) => return Err(bool_receiver(span, method)),
            (ExprType::Scalar(t), None) => ty = Some(*t),
            (_, Some(t)) => expect_scalar(t, arg, span)?,
            (ExprType::UntypedInt | ExprType::Unknown, None) => {}
            _ => return Err(invalid(span, "expected a constant scalar")),
        }
    }
    Ok(ty)
}

pub(crate) fn eval(
    name: &Name,
    const_args: Option<&[Length]>,
    values: &[ConstValue],
) -> Result<ConstValue, Diagnostic> {
    let span = name.span;
    let receiver = &values[0];
    let sequence = crate::const_fn_array_order::is_sequence_value(receiver);
    let method = method(name, const_args, values.len() - 1, Some(sequence))?;
    if matches!(method, "to_le_bytes" | "to_be_bytes") {
        return crate::const_fn_int_builtins::to_bytes(span, method, receiver);
    }
    if crate::const_fn_array_order::claims(method, sequence) {
        return crate::const_fn_array_order::eval(span, method, receiver, values.get(1));
    }
    if crate::const_fn_array_combinators::is_combinator(method) {
        let consts = const_args
            .unwrap_or_default()
            .iter()
            .map(|length| match length {
                Length::Known(n) => Ok(*n),
                Length::Symbolic(_) | Length::Deferred => {
                    Err(invalid(span, "const fn argument must be constant"))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        return crate::const_fn_array_combinators::eval(
            span,
            method,
            receiver,
            &consts,
            values.get(1),
        );
    }
    if method == "len" {
        let n = match receiver {
            ConstValue::Array(_, _, dims) => dims.first().copied().unwrap_or(0),
            ConstValue::RecordArray(items) => items.len() as u32,
            ConstValue::Bytes(bytes) => bytes.len() as u32,
            _ => {
                return Err(invalid(
                    span,
                    "`.len()` requires a constant array or byte string receiver",
                ));
            }
        };
        return Ok(ConstValue::Scalar(ScalarType::U32, n.into()));
    }
    if crate::const_fn_array_builtins::is_array_method(method) {
        return crate::const_fn_array_builtins::eval(span, method, receiver, values.get(1));
    }
    if crate::const_fn_int_math::arity(method).is_some() {
        return crate::const_fn_int_math::eval(span, method, values);
    }
    if crate::const_fn_int_exact::arity(method).is_some() {
        return crate::const_fn_int_exact::eval(span, method, values);
    }
    if crate::const_fn_int_overflow::arity(method).is_some() {
        return crate::const_fn_int_overflow::eval(span, method, values);
    }
    if crate::const_fn_int_signed::arity(method).is_some() {
        return crate::const_fn_int_signed::eval(span, method, values);
    }
    if crate::const_fn_int_shifts::arity(method).is_some() {
        return crate::const_fn_int_shifts::eval(span, method, values);
    }
    if crate::const_fn_int_widening::arity(method).is_some() {
        return crate::const_fn_int_widening::eval(span, method, values);
    }
    if crate::const_fn_int_sign_cast::arity(method).is_some() {
        return crate::const_fn_int_sign_cast::eval(span, method, receiver);
    }
    if crate::const_fn_int_pow_div::arity(method).is_some() {
        return crate::const_fn_int_pow_div::eval(span, method, values);
    }
    if crate::const_fn_seq_ascii::arity(method).is_some() {
        return crate::const_fn_seq_ascii::eval(span, method, values);
    }
    if method == "abs_diff" {
        return crate::const_fn_int_builtins::abs_diff(values, span);
    }
    if ordering(method) {
        return crate::const_fn_int_builtins::order(method, values, span);
    }
    let (ty, u, w) = operand(receiver, method, span)?;
    if unsigned_only(method) && ty.is_some_and(|t| !t.is_unsigned()) {
        return Err(not_unsigned(span, method));
    }
    let bits = match method {
        "is_power_of_two" => {
            return Ok(ConstValue::Scalar(
                ScalarType::Bool,
                u64::from(u.is_power_of_two()),
            ));
        }
        "ilog2" if u == 0 => return Err(invalid(span, "`.ilog2()` of zero is undefined")),
        "ilog2" => return Ok(count(u.ilog2())),
        "next_power_of_two" => return crate::const_fn_int_builtins::next_power(u, w, ty, span),
        "pow" => return crate::const_fn_int_builtins::pow(u, w, ty, &values[1], span),
        "signum" => {
            if !ty.is_some_and(ScalarType::is_signed) {
                return Err(not_signed(span, method));
            }
            match (extend(u, w) as i64).signum() {
                0 => 0,
                1 => 1,
                _ => mask(w),
            }
        }
        "count_ones" => return Ok(count(u.count_ones())),
        "count_zeros" => return Ok(count(w - u.count_ones())),
        "leading_zeros" => return Ok(count(u.leading_zeros() - (64 - w))),
        "trailing_zeros" => return Ok(count(if u == 0 { w } else { u.trailing_zeros() })),
        "reverse_bits" => u.reverse_bits() >> (64 - w),
        "swap_bytes" => u.swap_bytes() >> (64 - w),
        "rotate_left" | "rotate_right" => {
            let n = crate::const_fn_generics::number(values[1].clone(), span)? % w;
            let n = if method == "rotate_left" {
                n
            } else {
                (w - n) % w
            };
            if n == 0 {
                u
            } else {
                ((u << n) | (u >> (w - n))) & mask(w)
            }
        }
        _ => {
            if !ty.is_some_and(ScalarType::is_signed) {
                return Err(not_signed(span, method));
            }
            let s = extend(u, w) as i64;
            if s == i64::MIN >> (64 - w) {
                return Err(invalid(span, "`.abs()` of the signed minimum overflows"));
            }
            s.unsigned_abs()
        }
    };
    Ok(value(ty, w, bits))
}

fn count(n: u32) -> ConstValue {
    ConstValue::Scalar(ScalarType::U32, n.into())
}

pub(crate) fn mask(w: u32) -> u64 {
    u64::MAX >> (64 - w)
}

pub(crate) fn extend(u: u64, w: u32) -> u64 {
    (((u << (64 - w)) as i64) >> (64 - w)) as u64
}

pub(crate) fn operand(
    value: &ConstValue,
    method: &str,
    span: Span,
) -> Result<(Option<ScalarType>, u64, u32), Diagnostic> {
    if !matches!(
        value,
        ConstValue::Scalar(..) | ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_)
    ) {
        return Err(invalid(
            span,
            format!("built-in method `.{method}` requires an integer scalar receiver"),
        ));
    }
    match parts(value, span)? {
        (Some(ScalarType::Bool), _) => Err(bool_receiver(span, method)),
        (Some(t), bits) => {
            let w = t.width().unwrap_or(32);
            Ok((Some(t), bits & mask(w), w))
        }
        (None, _) => {
            let n = integer(value, span)?;
            if let Ok(n) = u32::try_from(n) {
                Ok((None, n.into(), 32))
            } else if let Ok(n) = u64::try_from(n) {
                Ok((None, n, 64))
            } else {
                Err(invalid(
                    span,
                    format!("built-in method `.{method}` needs a typed receiver for this value"),
                ))
            }
        }
    }
}

pub(crate) fn value(ty: Option<ScalarType>, w: u32, bits: u64) -> ConstValue {
    match ty {
        None if w == 64 => ConstValue::Wide(bits),
        None => ConstValue::Word(bits as u32),
        Some(t) => {
            let bits = if t.is_signed() { extend(bits, w) } else { bits };
            ConstValue::Scalar(
                t,
                if t.is_wide() {
                    bits
                } else {
                    bits as u32 as u64
                },
            )
        }
    }
}
