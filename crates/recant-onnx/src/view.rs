//! The layout ops (#968): `Flatten`, `Reshape`, `Squeeze` and `Unsqueeze`
//! between stages, on the int8 value itself or as `DequantizeLinear ->
//! op -> QuantizeLinear` with one scale and zero point.
//!
//! Each one only renames the shape of one sample: ONNX lays every value
//! out row-major, and these ops keep the order of the values. So the
//! importer gives them no stage, no store word and no statement: the next
//! stage reads the same words under the new shape ([`Flow`]). The shape
//! is checked against the op's rules on the whole value `[1, dims..]`, and
//! the result must keep its first dim, the batch, at 1:
//!
//! - `Flatten`: `axis` in `[-rank, rank]` (default 1), giving
//!   `[prod(dims[..axis]), prod(dims[axis..])]`;
//! - `Reshape`: a constant int64 1-D `shape` of at most
//!   [`MAX_DIMS`] values, each at least -1; at most one `-1`, which takes
//!   the remaining count; `0` copies the input dim at its index unless
//!   `allowzero = 1` (then it is a zero dim, refused); the product must be
//!   the input's;
//! - `Squeeze`: the constant int64 1-D `axes` input (opset 13; the
//!   attribute of older opsets is refused), each in `[-rank, rank - 1]`,
//!   none twice, each naming a dim of 1; with no axes, every dim of 1 (the
//!   batch too, so the result is refused unless another dim keeps it);
//! - `Unsqueeze`: the constant int64 1-D `axes` input, each in
//!   `[-rank', rank' - 1]` of the output rank `rank'` (at most
//!   [`MAX_DIMS`]), none twice.

use crate::ImportError;
use crate::proto::Node;
use crate::qparams::{Matcher, attr, label};
use crate::tensor::{INT64, MAX_DIMS, Tensor};
use crate::wellformed::Flow;

/// The layout ops.
pub(crate) const VIEWS: [&str; 4] = ["Flatten", "Reshape", "Squeeze", "Unsqueeze"];

fn refuse<T>(n: &Node, why: &'static str) -> Result<T, ImportError> {
    Err(ImportError::View {
        node: label(n),
        why,
    })
}

/// The 1-D int64 constant at input `i` of `n` (a `Reshape` shape, an
/// `axes`), at most [`MAX_DIMS`] values.
fn constant(mt: &Matcher<'_>, n: &Node, i: usize) -> Result<Vec<i64>, ImportError> {
    let t: &Tensor = mt.init(mt.arg(n, i)?)?;
    let ok =
        t.dtype == INT64 && matches!(t.dims.as_slice(), [d] if (0..=MAX_DIMS as i64).contains(d));
    match ok {
        true => t.ints(),
        false => Err(ImportError::Shape {
            tensor: t.name.clone(),
            dims: t.dims.clone(),
        }),
    }
}

/// The value of attribute `name` of `n`, the only one it may have: an int
/// in `ok` (any int when `ok` is empty), `default` when absent.
fn only_int(n: &Node, name: &str, default: i64, ok: &[i64]) -> Result<i64, ImportError> {
    let mut v = default;
    for a in &n.attrs {
        match (a.name == name, a.i) {
            (true, Some(i)) if ok.is_empty() || ok.contains(&i) => v = i,
            (true, _) => return Err(attr(n, name, "not a value this op reads")),
            (false, _) => return Err(attr(n, &a.name, "not read for this op")),
        }
    }
    Ok(v)
}

/// A `Squeeze` or `Unsqueeze` has no attribute: since opset 13 its axes
/// are input 1.
fn no_attrs(n: &Node) -> Result<(), ImportError> {
    match n.attrs.first() {
        Some(a) if a.name == "axes" => {
            Err(attr(n, "axes", "opset 13 and later read axes as input 1"))
        }
        Some(a) => Err(attr(n, &a.name, "not read for this op")),
        None => Ok(()),
    }
}

/// `axes` normalized against rank `r`, refused when one is out of range or
/// given twice; sorted.
fn axes(n: &Node, given: &[i64], r: usize) -> Result<Vec<usize>, ImportError> {
    let r = r as i64;
    let mut out = Vec::with_capacity(given.len());
    for a in given {
        if !(-r..r).contains(a) {
            return refuse(n, "an axis outside [-rank, rank - 1]");
        }
        out.push(if *a < 0 { a + r } else { *a } as usize);
    }
    out.sort_unstable();
    match out.windows(2).any(|w| w[0] == w[1]) {
        true => refuse(n, "an axis given twice"),
        false => Ok(out),
    }
}

fn product(d: &[i64]) -> i64 {
    d.iter().product()
}

/// The layout op `n` applied to the flow's shape.
pub(crate) fn view(mt: &Matcher<'_>, n: &Node, flow: &mut Flow) -> Result<(), ImportError> {
    let full: Vec<i64> = std::iter::once(1)
        .chain(flow.dims.iter().map(|d| *d as i64))
        .collect();
    let r = full.len();
    let total = product(&full);
    let out = match n.op.as_str() {
        "Flatten" => {
            let axis = only_int(n, "axis", 1, &[])?;
            if !(-(r as i64)..=r as i64).contains(&axis) {
                return Err(attr(n, "axis", "outside [-rank, rank]"));
            }
            let a = if axis < 0 { axis + r as i64 } else { axis } as usize;
            vec![product(&full[..a]), product(&full[a..])]
        }
        "Reshape" => {
            let allowzero = only_int(n, "allowzero", 0, &[0, 1])?;
            reshape(n, &full, &constant(mt, n, 1)?, allowzero == 1)?
        }
        "Squeeze" => {
            no_attrs(n)?;
            let picked = match n.inputs.get(1).filter(|s| !s.is_empty()) {
                Some(_) => axes(n, &constant(mt, n, 1)?, r)?,
                None => (0..r).filter(|d| full[*d] == 1).collect(),
            };
            if picked.iter().any(|d| full[*d] != 1) {
                return refuse(n, "it squeezes a dim that is not 1");
            }
            (0..r)
                .filter(|d| !picked.contains(d))
                .map(|d| full[d])
                .collect()
        }
        _ => {
            no_attrs(n)?;
            let given = constant(mt, n, 1)?;
            let r2 = r + given.len();
            if r2 > MAX_DIMS {
                return refuse(n, "its output rank passes 8");
            }
            let picked = axes(n, &given, r2)?;
            let mut rest = full.iter();
            (0..r2)
                .map(|d| match picked.contains(&d) {
                    true => 1,
                    false => *rest.next().unwrap_or(&1),
                })
                .collect()
        }
    };
    if out.first() != Some(&1) {
        return refuse(n, "its batch dim is not 1: one sample is read");
    }
    if product(&out) != total {
        return refuse(n, "its output holds another number of values");
    }
    flow.dims = out[1..].iter().map(|d| *d as usize).collect();
    Ok(())
}

/// A `Reshape` of `full` to `shape`.
fn reshape(
    n: &Node,
    full: &[i64],
    shape: &[i64],
    allowzero: bool,
) -> Result<Vec<i64>, ImportError> {
    if shape.iter().filter(|d| **d == -1).count() > 1 {
        return refuse(n, "its shape has more than one -1");
    }
    let mut out = Vec::with_capacity(shape.len());
    for (i, d) in shape.iter().enumerate() {
        out.push(match *d {
            0 if allowzero => return refuse(n, "its shape has a zero dim"),
            0 => match full.get(i) {
                Some(v) => *v,
                None => return refuse(n, "a 0 copies a dim the input does not have"),
            },
            d if d < -1 => return refuse(n, "its shape has a dim below -1"),
            d => d,
        });
    }
    let known = out
        .iter()
        .filter(|d| **d != -1)
        .try_fold(1i64, |p, d| p.checked_mul(*d));
    let total = product(full);
    let Some(known) = known.filter(|k| *k > 0 && total % k == 0) else {
        return refuse(n, "its shape's product is not the input's");
    };
    for d in out.iter_mut().filter(|d| **d == -1) {
        *d = total / known;
    }
    Ok(out)
}
