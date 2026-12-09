use recant_syntax::lexer::{Kind, Token};

pub(crate) const UNTYPED: &str = "{integer}";
pub(crate) const BYTES: &str = "{bytes}";

pub(crate) fn fits(tokens: &[Token], mut start: usize, mut end: usize, ty: &str) -> bool {
    let Some((min, max)) = bounds(ty) else {
        return false;
    };
    while start + 1 < end
        && tokens[start].text == "("
        && crate::const_receiver::opener(tokens, end - 1) == Some(start)
    {
        start += 1;
        end -= 1;
    }
    let value = match &tokens[start..end] {
        [tok] => literal(tok),
        [minus, tok] if minus.text == "-" => literal(tok).map(|n| -n),
        _ => None,
    };
    value.is_some_and(|n| min <= n && n <= max)
}

fn bounds(ty: &str) -> Option<(i128, i128)> {
    Some(match ty {
        "u8" => (0, i128::from(u8::MAX)),
        "i8" => (i128::from(i8::MIN), i128::from(i8::MAX)),
        "u16" => (0, i128::from(u16::MAX)),
        "i16" => (i128::from(i16::MIN), i128::from(i16::MAX)),
        "u32" => (0, i128::from(u32::MAX)),
        "i32" => (i128::from(i32::MIN), i128::from(i32::MAX)),
        "u64" => (0, i128::from(u64::MAX)),
        "i64" => (i128::from(i64::MIN), i128::from(i64::MAX)),
        _ => return None,
    })
}

fn literal(token: &Token) -> Option<i128> {
    match token.kind {
        Kind::Number(n) => Some(i128::from(n)),
        Kind::WideNumber(n) => Some(i128::from(n)),
        _ => None,
    }
}

pub(crate) fn typed(ty: &str) -> bool {
    width(ty).is_some()
}

pub(crate) fn signed(ty: &str) -> bool {
    typed(ty) && ty.starts_with('i')
}

fn integer(ty: &str) -> bool {
    ty == UNTYPED || width(ty).is_some()
}

fn width(ty: &str) -> Option<u32> {
    Some(match ty {
        "u8" | "i8" => 1,
        "u16" | "i16" => 2,
        "u32" | "i32" => 4,
        "u64" | "i64" => 8,
        _ => return None,
    })
}

fn unsigned(ty: &str) -> &str {
    match ty {
        "i8" => "u8",
        "i16" => "u16",
        "i32" => "u32",
        "i64" => "u64",
        other => other,
    }
}

pub(crate) fn merge(types: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let mut known: Option<String> = None;
    for ty in types {
        let ty = ty?;
        if ty == UNTYPED {
            continue;
        }
        if known.as_ref().is_some_and(|k| *k != ty) {
            return None;
        }
        known = Some(ty);
    }
    Some(known.unwrap_or_else(|| UNTYPED.into()))
}

pub(crate) fn item(sequence: &str) -> Option<&str> {
    if sequence == BYTES {
        return Some("u8");
    }
    let inner = sequence.strip_prefix('[')?.strip_suffix(']')?;
    Some(inner.rsplit_once(';')?.0.trim())
}

pub(crate) fn resized(method: &str, count: &str, shape: &str) -> Option<String> {
    let (element, length) = shape
        .strip_prefix('[')?
        .strip_suffix(']')?
        .rsplit_once(';')?;
    let (element, length) = (element.trim(), length.trim().parse::<u32>().ok()?);
    let count = count.parse::<u32>().ok()?;
    let rest = length.checked_sub(count).filter(|rest| *rest > 0);
    match method {
        "repeat" => {
            let total = length.checked_mul(count).filter(|total| *total > 0)?;
            Some(format!("[{element}; {total}]"))
        }
        "skip" => Some(format!("[{element}; {}]", rest?)),
        _ if count > 0 => Some(format!("([{element}; {count}], [{element}; {}])", rest?)),
        _ => None,
    }
}

fn ends(method: &str, shape: &str) -> Option<String> {
    let (element, length) = shape
        .strip_prefix('[')?
        .strip_suffix(']')?
        .rsplit_once(';')?;
    let element = element.trim();
    let rest = length.trim().parse::<u32>().ok()?.checked_sub(1)?;
    let rest = (rest > 0).then(|| format!("[{element}; {rest}]"))?;
    Some(match method {
        "split_first" => format!("({element}, {rest})"),
        _ => format!("({rest}, {element})"),
    })
}

const ASCII_TESTS: [&str; 12] = [
    "is_ascii",
    "eq_ignore_ascii_case",
    "is_ascii_digit",
    "is_ascii_alphabetic",
    "is_ascii_alphanumeric",
    "is_ascii_hexdigit",
    "is_ascii_uppercase",
    "is_ascii_lowercase",
    "is_ascii_whitespace",
    "is_ascii_control",
    "is_ascii_graphic",
    "is_ascii_punctuation",
];
const ASCII_FOLDS: [&str; 2] = ["to_ascii_uppercase", "to_ascii_lowercase"];

pub(crate) fn ascii(method: &str) -> bool {
    ASCII_TESTS.contains(&method) || ASCII_FOLDS.contains(&method)
}

pub(crate) fn stores(method: &str, receiver: &str, value: Option<&str>, signless: bool) -> bool {
    !matches!(method, "set" | "fill")
        || match value {
            Some(UNTYPED) => signless,
            Some(ty) => item(receiver) == Some(ty),
            None => false,
        }
}

pub(crate) fn returns(method: &str, receiver: &str, args: &[Option<String>]) -> Option<String> {
    let byte = receiver == "u8" || item(receiver) == Some("u8");
    if ascii(method) {
        return byte.then(|| match ASCII_FOLDS.contains(&method) {
            true => receiver.to_owned(),
            false => "bool".into(),
        });
    }
    if crate::const_pow_div_catalog::listed(method) {
        return crate::const_pow_div_catalog::called(method, receiver, args);
    }
    if integer(receiver) {
        return scalar(method, receiver, args);
    }
    let element = item(receiver)?;
    match method {
        "len" | "count" => Some("u32".into()),
        "contains" | "starts_with" | "ends_with" | "is_sorted" => Some("bool".into()),
        "sort" if width(element).is_none() => None,
        "reverse" | "sort" | "rotate_left" | "rotate_right" | "set" | "swap" | "fill" => {
            Some(receiver.to_owned())
        }
        "first" | "last" => Some(element.to_owned()),
        "split_first" | "split_last" => ends(method, receiver),
        "transpose" if args.is_empty() => {
            crate::const_array_shape::transposed(receiver).filter(|ty| !ty.contains("; _]"))
        }
        "min" | "max" | "sum" | "product" if width(element).is_some() => Some(element.to_owned()),
        _ => None,
    }
}

fn scalar(method: &str, receiver: &str, args: &[Option<String>]) -> Option<String> {
    let unified = || {
        let peers = args.iter().cloned();
        merge(std::iter::once(Some(receiver.to_owned())).chain(peers)).filter(|ty| integer(ty))
    };
    let count = || matches!(args, [Some(n)] if n == "u32" || n == UNTYPED);
    match method {
        "wrapping_shl" | "wrapping_shr" | "unbounded_shl" | "unbounded_shr" => {
            count().then(|| receiver.to_owned())
        }
        "overflowing_shl" | "overflowing_shr" => count().then(|| format!("({receiver}, bool)")),
        "wrapping_abs" | "overflowing_abs" if !args.is_empty() || !signed(receiver) => None,
        "wrapping_abs" => Some(receiver.to_owned()),
        "overflowing_abs" => Some(format!("({receiver}, bool)")),
        "widening_mul" | "carrying_mul"
            if args.len() != 1 + usize::from(method == "carrying_mul") =>
        {
            None
        }
        "widening_mul" | "carrying_mul" => unified()
            .filter(|ty| !signed(ty))
            .map(|ty| format!("({ty}, {ty})")),
        "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros" | "leading_ones"
        | "trailing_ones" | "ilog2" | "ilog10" | "ilog" => Some("u32".into()),
        "is_power_of_two" | "is_multiple_of" => Some("bool".into()),
        "to_le_bytes" | "to_be_bytes" => Some(format!("[u8; {}]", width(receiver).unwrap_or(4))),
        "reverse_bits" | "swap_bytes" | "rotate_left" | "rotate_right" | "pow" | "abs"
        | "signum" | "next_power_of_two" | "wrapping_neg" | "isqrt" => Some(receiver.to_owned()),
        "min" | "max" | "clamp" | "wrapping_add" | "wrapping_sub" | "wrapping_mul"
        | "saturating_add" | "saturating_sub" | "saturating_mul" | "div_ceil"
        | "next_multiple_of" | "midpoint" | "div_euclid" | "rem_euclid" => unified(),
        "is_positive" | "is_negative" => signed(receiver).then(|| "bool".into()),
        "saturating_abs" | "saturating_neg" => signed(receiver).then(|| receiver.to_owned()),
        "unsigned_abs" => signed(receiver).then(|| unsigned(receiver).to_owned()),
        "abs_diff" => unified().map(|ty| unsigned(&ty).to_owned()),
        "overflowing_neg" => Some(format!("({receiver}, bool)")),
        "overflowing_add" | "overflowing_sub" | "overflowing_mul" => {
            unified().map(|ty| format!("({ty}, bool)"))
        }
        "carrying_add" | "borrowing_sub" => {
            let flag = args.get(1).and_then(Option::as_deref) == Some("bool");
            let sum = merge([Some(receiver.to_owned()), args.first().cloned().flatten()]);
            sum.filter(|ty| flag && integer(ty) && !signed(ty))
                .map(|ty| format!("({ty}, bool)"))
        }
        _ => None,
    }
}
