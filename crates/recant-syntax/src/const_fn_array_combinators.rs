use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_fn_array_ops::leaves;
use crate::const_fn_check::value_type;
use crate::const_record_reads::elements;
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) fn is_combinator(method: &str) -> bool {
    matches!(
        method,
        "concat"
            | "slice"
            | "take"
            | "chunks"
            | "windows"
            | "flatten"
            | "enumerate"
            | "zip"
            | "repeat"
            | "skip"
            | "split_at"
            | "split_first"
            | "split_last"
            | "transpose"
    )
}

pub(crate) fn const_arity(method: &str) -> usize {
    match method {
        "slice" => 2,
        "take" | "chunks" | "windows" | "repeat" | "skip" | "split_at" => 1,
        _ => 0,
    }
}

pub(crate) type Cell = Option<(ScalarType, Vec<u32>)>;

pub(crate) fn cell(value: &ConstValue) -> Cell {
    match value {
        ConstValue::Array(ty, _, dims) => Some((*ty, dims[1..].to_vec())),
        _ => None,
    }
}

pub(crate) fn operand_error(method: &str, role: &str, span: Span) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a constant array or byte string {role}"),
    )
}

pub(crate) fn grid_error(method: &str, span: Span) -> Diagnostic {
    invalid(
        span,
        format!("`.{method}()` requires a two-dimensional array receiver"),
    )
}

pub(crate) fn mixed_error(span: Span) -> Diagnostic {
    invalid(span, "`.concat()` cannot mix an array with a byte string")
}

pub(crate) fn tuple(left: ConstValue, right: ConstValue) -> ConstValue {
    ConstValue::Record(
        String::new(),
        vec![("0".to_owned(), left), ("1".to_owned(), right)].into(),
    )
}

pub(crate) fn compatible(
    method: &str,
    left: &ConstValue,
    right: &ConstValue,
    span: Span,
) -> Result<(), Diagnostic> {
    let (a, b) = (value_type(left), value_type(right));
    crate::const_fn_records::expect(&a, &b, span)
        .or_else(|_| crate::const_fn_records::expect(&b, &a, span))
        .map_err(|_| {
            invalid(
                span,
                format!("`.{method}()` requires arrays of the same element type"),
            )
        })
}

pub(crate) fn pack(
    items: Vec<ConstValue>,
    cell: &Cell,
    method: &str,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    if items.is_empty() {
        return Err(invalid(
            span,
            format!("`.{method}()` would produce a zero-length array"),
        ));
    }
    if items.iter().map(leaves).sum::<usize>() > 1024 {
        return Err(invalid(
            span,
            format!("`.{method}()` result exceeds 1024 scalar leaves"),
        ));
    }
    if let Some((ty, inner)) = cell {
        let mut words = Vec::new();
        let typed = items.iter().all(|item| match item {
            ConstValue::Scalar(t, bits) if t == ty && inner.is_empty() => {
                words.push(*bits);
                true
            }
            ConstValue::Array(t, bits, dims) if t == ty && dims == inner => {
                words.extend(bits.iter().copied());
                true
            }
            _ => false,
        });
        if typed {
            let mut dims = vec![items.len() as u32];
            dims.extend(inner);
            return Ok(ConstValue::Array(*ty, words.into(), dims));
        }
    }
    Ok(ConstValue::RecordArray(items.into()))
}

fn sequence(
    value: &ConstValue,
    method: &str,
    role: &str,
    span: Span,
) -> Result<(Vec<ConstValue>, Cell), Diagnostic> {
    match value {
        ConstValue::Bytes(bytes) if bytes.is_empty() => Err(invalid(
            span,
            format!("`.{method}()` cannot take an empty byte string"),
        )),
        ConstValue::Bytes(bytes) => Ok((
            bytes
                .iter()
                .map(|b| ConstValue::Scalar(ScalarType::U8, u64::from(*b)))
                .collect(),
            Some((ScalarType::U8, Vec::new())),
        )),
        ConstValue::Array(..) | ConstValue::RecordArray(_) => {
            Ok((elements(value, span)?, cell(value)))
        }
        _ => Err(operand_error(method, role, span)),
    }
}

fn range(
    method: &str,
    consts: &[u32],
    len: usize,
    span: Span,
) -> Result<(usize, usize), Diagnostic> {
    let len = len as u64;
    let (start, count, spelling) = match method {
        "take" => (0, u64::from(consts[0]), format!("take::<{}>", consts[0])),
        _ => (
            u64::from(consts[0]),
            u64::from(consts[1]),
            format!("slice::<{}, {}>", consts[0], consts[1]),
        ),
    };
    if start.checked_add(count).is_none_or(|end| end > len) {
        return Err(invalid(
            span,
            format!("`.{spelling}()` is out of bounds for length {len}"),
        ));
    }
    Ok((start as usize, count as usize))
}

fn concat(a: &ConstValue, b: &ConstValue, span: Span) -> Result<ConstValue, Diagnostic> {
    match (a, b) {
        (ConstValue::Bytes(x), ConstValue::Bytes(y)) => {
            return Ok(ConstValue::Bytes(
                x.iter().chain(y.iter()).copied().collect::<Vec<_>>().into(),
            ));
        }
        (ConstValue::Bytes(_), ConstValue::Array(..) | ConstValue::RecordArray(_))
        | (ConstValue::Array(..) | ConstValue::RecordArray(_), ConstValue::Bytes(_)) => {
            return Err(mixed_error(span));
        }
        _ => {}
    }
    let (x, cx) = sequence(a, "concat", "receiver", span)?;
    let (y, cy) = sequence(b, "concat", "argument", span)?;
    if let Some(first) = x.first() {
        for item in &y {
            compatible("concat", first, item, span)?;
        }
    }
    let target = x.iter().chain(&y).find_map(|item| match item {
        ConstValue::Scalar(ty, _) if *ty != ScalarType::Word => Some(*ty),
        _ => None,
    });
    let items = x
        .into_iter()
        .chain(y)
        .map(|item| match (target, &item) {
            (Some(ty), ConstValue::Integer(_) | ConstValue::Word(_) | ConstValue::Wide(_)) => {
                crate::const_fn_scalar::coerce(ty, item, span)
            }
            _ => Ok(item),
        })
        .collect::<Result<Vec<_>, _>>()?;
    pack(items, &cx.or(cy), "concat", span)
}

fn groups(
    method: &str,
    items: &[ConstValue],
    cell: &Cell,
    width: u32,
    span: Span,
) -> Result<ConstValue, Diagnostic> {
    let (k, n) = (width as usize, items.len());
    if k == 0 {
        return Err(invalid(
            span,
            format!("`.{method}::<0>()` requires a length of at least 1"),
        ));
    }
    let starts: Vec<usize> = if method == "chunks" {
        if !n.is_multiple_of(k) {
            return Err(invalid(
                span,
                format!("`.chunks::<{k}>()` requires a length divisible by {k}, found {n}"),
            ));
        }
        (0..n).step_by(k).collect()
    } else {
        if k > n {
            return Err(invalid(
                span,
                format!("`.windows::<{k}>()` is longer than the array length {n}"),
            ));
        }
        (0..=n - k).collect()
    };
    let size = items.first().map_or(1, leaves);
    if starts.len().saturating_mul(k).saturating_mul(size) > 1024 {
        return Err(invalid(
            span,
            format!("`.{method}()` result exceeds 1024 scalar leaves"),
        ));
    }
    let rows = starts
        .into_iter()
        .map(|start| pack(items[start..start + k].to_vec(), cell, method, span))
        .collect::<Result<Vec<_>, _>>()?;
    let outer = cell.as_ref().map(|(ty, inner)| {
        let mut dims = vec![width];
        dims.extend(inner);
        (*ty, dims)
    });
    pack(rows, &outer, method, span)
}

pub(crate) fn grid(
    method: &str,
    receiver: &ConstValue,
    span: Span,
) -> Result<(Vec<Vec<ConstValue>>, Cell), Diagnostic> {
    let nested = |row: &ConstValue| {
        matches!(
            row,
            ConstValue::Array(..) | ConstValue::RecordArray(_) | ConstValue::Bytes(_)
        )
    };
    let rows = match receiver {
        ConstValue::Array(_, _, dims) if dims.len() >= 2 => elements(receiver, span)?,
        ConstValue::RecordArray(rows) if !rows.is_empty() && rows.iter().all(nested) => {
            rows.to_vec()
        }
        _ => return Err(grid_error(method, span)),
    };
    let mut item = None;
    let mut grid = Vec::new();
    for row in &rows {
        let (items, cell) = sequence(row, method, "receiver", span)?;
        item = item.or(cell);
        grid.push(items);
    }
    Ok((grid, item))
}

fn flatten(receiver: &ConstValue, span: Span) -> Result<ConstValue, Diagnostic> {
    let (grid, item) = grid("flatten", receiver, span)?;
    pack(grid.into_iter().flatten().collect(), &item, "flatten", span)
}

fn repeat(receiver: &ConstValue, k: u32, span: Span) -> Result<ConstValue, Diagnostic> {
    let too_large = || {
        invalid(
            span,
            format!("`.repeat::<{k}>()` result exceeds 1024 scalar leaves"),
        )
    };
    let k = k as usize;
    if let ConstValue::Bytes(bytes) = receiver {
        if k > 1 && bytes.len().saturating_mul(k) > 1024 {
            return Err(too_large());
        }
        return Ok(ConstValue::Bytes(bytes.repeat(k).into()));
    }
    if k == 0 {
        return Err(invalid(
            span,
            "`.repeat::<0>()` would produce a zero-length array",
        ));
    }
    let (items, cell) = sequence(receiver, "repeat", "receiver", span)?;
    if items.iter().map(leaves).sum::<usize>().saturating_mul(k) > 1024 {
        return Err(too_large());
    }
    let tiled = (0..k).flat_map(|_| items.iter().cloned()).collect();
    pack(tiled, &cell, "repeat", span)
}

fn split(
    span: Span,
    method: &str,
    receiver: &ConstValue,
    k: u32,
) -> Result<ConstValue, Diagnostic> {
    let at = k as usize;
    let bounds = |len: usize| {
        if at > len {
            return Err(invalid(
                span,
                format!("`.{method}::<{k}>()` is out of bounds for length {len}"),
            ));
        }
        Ok(())
    };
    if let ConstValue::Bytes(bytes) = receiver {
        bounds(bytes.len())?;
        let tail = ConstValue::Bytes(bytes[at..].into());
        return Ok(match method {
            "skip" => tail,
            _ => tuple(ConstValue::Bytes(bytes[..at].into()), tail),
        });
    }
    let (items, cell) = sequence(receiver, method, "receiver", span)?;
    bounds(items.len())?;
    let tail = pack(items[at..].to_vec(), &cell, method, span)?;
    Ok(match method {
        "skip" => tail,
        _ => tuple(pack(items[..at].to_vec(), &cell, method, span)?, tail),
    })
}

fn ends(span: Span, method: &str, receiver: &ConstValue) -> Result<ConstValue, Diagnostic> {
    let first = method == "split_first";
    let order = |item: ConstValue, rest: ConstValue| match first {
        true => tuple(item, rest),
        false => tuple(rest, item),
    };
    if let ConstValue::Bytes(bytes) = receiver {
        let (item, rest) = match first {
            true => bytes.split_first(),
            false => bytes.split_last(),
        }
        .ok_or_else(|| {
            invalid(
                span,
                format!("`.{method}()` cannot take an empty byte string"),
            )
        })?;
        let item = ConstValue::Scalar(ScalarType::U8, u64::from(*item));
        return Ok(order(item, ConstValue::Bytes(rest.into())));
    }
    let (items, cell) = sequence(receiver, method, "receiver", span)?;
    let (item, rest) = match first {
        true => items.split_first(),
        false => items.split_last(),
    }
    .ok_or_else(|| operand_error(method, "receiver", span))?;
    Ok(order(
        item.clone(),
        pack(rest.to_vec(), &cell, method, span)?,
    ))
}

pub(crate) fn eval(
    span: Span,
    method: &str,
    receiver: &ConstValue,
    consts: &[u32],
    arg: Option<&ConstValue>,
) -> Result<ConstValue, Diagnostic> {
    let arg = || arg.ok_or_else(|| operand_error(method, "argument", span));
    match method {
        "concat" => concat(receiver, arg()?, span),
        "flatten" => flatten(receiver, span),
        "repeat" => repeat(receiver, consts[0], span),
        "skip" | "split_at" => split(span, method, receiver, consts[0]),
        "split_first" | "split_last" => ends(span, method, receiver),
        "transpose" => crate::const_fn_array_transpose::eval(receiver, span),
        "slice" | "take" => {
            if let ConstValue::Bytes(bytes) = receiver {
                let (start, count) = range(method, consts, bytes.len(), span)?;
                return Ok(ConstValue::Bytes(bytes[start..start + count].into()));
            }
            let (items, cell) = sequence(receiver, method, "receiver", span)?;
            let (start, count) = range(method, consts, items.len(), span)?;
            pack(items[start..start + count].to_vec(), &cell, method, span)
        }
        "chunks" | "windows" => {
            let (items, cell) = sequence(receiver, method, "receiver", span)?;
            groups(method, &items, &cell, consts[0], span)
        }
        "enumerate" => {
            let (items, _) = sequence(receiver, method, "receiver", span)?;
            let pairs = items
                .into_iter()
                .enumerate()
                .map(|(i, item)| tuple(ConstValue::Scalar(ScalarType::U32, i as u64), item))
                .collect();
            pack(pairs, &None, method, span)
        }
        _ => {
            let (left, _) = sequence(receiver, method, "receiver", span)?;
            let (right, _) = sequence(arg()?, method, "argument", span)?;
            if left.len() != right.len() {
                return Err(invalid(
                    span,
                    format!(
                        "cannot zip arrays of different lengths ({} vs {})",
                        left.len(),
                        right.len()
                    ),
                ));
            }
            let pairs = left
                .into_iter()
                .zip(right)
                .map(|(a, b)| tuple(a, b))
                .collect();
            pack(pairs, &None, method, span)
        }
    }
}
