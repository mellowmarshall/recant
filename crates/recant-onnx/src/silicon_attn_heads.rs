#![doc = "Causal mask, head layout, reshape/transpose, and power-of-two shift helpers for ReLU attention parsing."]

use crate::ImportError;
use crate::graph::QParams;
use crate::linear::{LinearLayer, check_no_attrs};
use crate::parse_attention_qdq::{ValKind, scalar_factor, to_float};
use crate::proto::Node;
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::tensor::{BOOL, INT8, INT64};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeadLayout {
    Single,
    Batched(usize),
    Split(usize),
}

impl HeadLayout {
    pub(crate) fn heads(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Batched(h) | Self::Split(h) => h,
        }
    }
}

pub(crate) struct AttnBranch<'g> {
    pub(crate) layout: HeadLayout,
    pub(crate) values: Vec<(&'g str, ValKind)>,
    pub(crate) role: usize,
}

pub(crate) fn exact_pow2_shift(ratio: f64) -> Option<u8> {
    if !(ratio.is_finite() && ratio >= 1.0) {
        return None;
    }
    let bits = ratio.to_bits();
    let frac = bits & ((1u64 << 52) - 1);
    if frac != 0 {
        return None;
    }
    let exp = ((bits >> 52) & 0x7ff) as i32 - 1023;
    if (0..=30).contains(&exp) {
        Some(exp as u8)
    } else {
        None
    }
}

pub(crate) fn follows(mt: &Matcher<'_>, v: &str, op: &str) -> bool {
    matches!(mt.live(v).as_slice(), [i] if mt.g.nodes[*i].op == op)
}

pub(crate) fn permutation(n: &Node, want: &[i64]) -> bool {
    matches!(n.attrs.as_slice(), [a] if a.name == "perm" && a.ints == want
        && a.i.is_none() && a.f.is_none() && a.s.is_none() && !a.other)
}

pub(crate) fn read_op<'g>(
    mt: &mut Matcher<'g>,
    v: &str,
    op: &str,
) -> Result<&'g Node, ImportError> {
    let n = mt.sole(v)?;
    if n.op != op || n.inputs[0] != v {
        return refuse(format!("expected {op} consuming {v:?} at input 0"));
    }
    Ok(n)
}

fn check_causal_shape(
    dims: &[i64],
    s: usize,
    score_rank: usize,
    h_batch: usize,
) -> Result<usize, ImportError> {
    let s64 = s as i64;
    let h64 = h_batch as i64;
    let ok = match dims {
        [r, c] if *r == s64 && *c == s64 => Some(1usize),
        [1, r, c] if score_rank >= 3 && *r == s64 && *c == s64 => Some(1),
        [1, 1, r, c] if score_rank == 4 && *r == s64 && *c == s64 => Some(1),
        [h, r, c] if score_rank == 3 && h_batch > 1 && *h == h64 && *r == s64 && *c == s64 => {
            Some(h_batch)
        }
        [1, h, r, c] if score_rank == 4 && h_batch > 1 && *h == h64 && *r == s64 && *c == s64 => {
            Some(h_batch)
        }
        _ => None,
    };
    ok.ok_or_else(|| {
        ImportError::Graph(format!(
            "causal mask shape {dims:?} does not match score rank {score_rank} (S={s}, H={h_batch})"
        ))
    })
}

fn check_zero_const(mt: &Matcher<'_>, name: &str, is_float: bool) -> Result<(), ImportError> {
    let t = mt.init(name)?;
    if !t.dims.is_empty() && t.dims != [1] {
        return Err(ImportError::Shape {
            tensor: t.name.clone(),
            dims: t.dims.clone(),
        });
    }
    if is_float {
        let fs = t.floats()?;
        if fs.is_empty() || fs.iter().any(|&v| v != 0.0) {
            return refuse(format!("Where fill tensor {name:?} must be exact 0.0"));
        }
    } else {
        if t.dtype != INT8 {
            return Err(ImportError::Dtype {
                tensor: t.name.clone(),
                dtype: t.dtype,
            });
        }
        let vs = t.ints()?;
        if vs.is_empty() || vs.iter().any(|&v| v != 0) {
            return refuse(format!("Where fill tensor {name:?} must be exact 0"));
        }
    }
    Ok(())
}

pub(crate) fn try_causal_mask<'g>(
    mt: &mut Matcher<'g>,
    cur: &'g str,
    is_float: bool,
    s: usize,
    score_rank: usize,
    h_batch: usize,
) -> Result<Option<&'g str>, ImportError> {
    let live = mt.live(cur);
    let &[idx] = live.as_slice() else {
        return Ok(None);
    };
    match mt.g.nodes[idx].op.as_str() {
        "Where" => {
            let n = mt.sole(cur)?;
            check_no_attrs(n)?;
            let cond = mt.init(&n.inputs[0])?;
            if cond.dtype != BOOL {
                return Err(ImportError::Dtype {
                    tensor: cond.name.clone(),
                    dtype: cond.dtype,
                });
            }
            let reps = check_causal_shape(&cond.dims, s, score_rank, h_batch)?;
            let bs = cond.bools()?;
            let keep_on_true = if n.inputs[1] == cur {
                check_zero_const(mt, &n.inputs[2], is_float)?;
                true
            } else if n.inputs[2] == cur {
                check_zero_const(mt, &n.inputs[1], is_float)?;
                false
            } else {
                return refuse(format!("{} does not select attention scores", label(n)));
            };
            for rep in 0..reps {
                let base = rep * s * s;
                for i in 0..s {
                    for j in 0..s {
                        let want = if keep_on_true { j <= i } else { j > i };
                        if bs[base + i * s + j] != want {
                            return refuse(format!(
                                "{}: Where mask at ({i},{j}) is not an exact causal lower-triangular mask",
                                label(n)
                            ));
                        }
                    }
                }
            }
            Ok(Some(output(n)?))
        }
        "Mul" => {
            let node = &mt.g.nodes[idx];
            let other = node
                .inputs
                .iter()
                .find(|inp| inp.as_str() != cur)
                .ok_or_else(|| ImportError::Graph(format!("{} missing mask input", label(node))))?;
            let Ok(t) = mt.init(other) else {
                return Ok(None);
            };
            if t.dims.len() < 2 {
                return Ok(None);
            }
            let n = mt.sole(cur)?;
            check_no_attrs(n)?;
            let reps = check_causal_shape(&t.dims, s, score_rank, h_batch)?;
            if is_float {
                let fs = t.floats()?;
                for rep in 0..reps {
                    let base = rep * s * s;
                    for i in 0..s {
                        for j in 0..s {
                            let want = if j <= i { 1.0f32 } else { 0.0f32 };
                            if fs[base + i * s + j] != want {
                                return refuse(format!(
                                    "{}: Mul mask at ({i},{j}) is not an exact binary causal mask",
                                    label(n)
                                ));
                            }
                        }
                    }
                }
            } else {
                if t.dtype != INT8 {
                    return Err(ImportError::Dtype {
                        tensor: t.name.clone(),
                        dtype: t.dtype,
                    });
                }
                let vs = t.ints()?;
                for rep in 0..reps {
                    let base = rep * s * s;
                    for i in 0..s {
                        for j in 0..s {
                            let want = i64::from(j <= i);
                            if vs[base + i * s + j] != want {
                                return refuse(format!(
                                    "{}: Mul mask at ({i},{j}) is not an exact binary causal mask",
                                    label(n)
                                ));
                            }
                        }
                    }
                }
            }
            Ok(Some(output(n)?))
        }
        _ => Ok(None),
    }
}

pub(crate) fn reshape_tensor<'g>(
    mt: &mut Matcher<'g>,
    v: &str,
    input: &[usize],
    out_rank: usize,
) -> Result<(&'g str, Vec<usize>), ImportError> {
    let n = read_op(mt, v, "Reshape")?;
    if !n.attrs.is_empty()
        && !matches!(n.attrs.as_slice(), [a] if a.name == "allowzero" && a.i == Some(0) && !a.other && a.f.is_none() && a.s.is_none() && a.ints.is_empty())
    {
        return Err(attr(n, "allowzero", "expected default Reshape semantics"));
    }
    let t = mt.init(&n.inputs[1])?;
    if t.dtype != INT64 || t.dims != [out_rank as i64] {
        return Err(ImportError::Shape {
            tensor: t.name.clone(),
            dims: t.dims.clone(),
        });
    }
    let mut dims = Vec::with_capacity(out_rank);
    let mut inferred = None;
    let mut remaining: usize = input.iter().product();
    for (i, x) in t.ints()?.into_iter().enumerate() {
        let dim = match x {
            -1 if inferred.is_none() => {
                inferred = Some(i);
                1
            }
            0 if i < input.len() => input[i],
            _ => usize::try_from(x).unwrap_or(0),
        };
        if dim == 0 || !remaining.is_multiple_of(dim) {
            return refuse(format!("{} invalid reshape dimension", label(n)));
        }
        remaining /= dim;
        dims.push(dim);
    }
    if let Some(i) = inferred {
        dims[i] = remaining;
    } else if remaining != 1 {
        return refuse("reshape changes element count".into());
    }
    Ok((output(n)?, dims))
}

fn check_head_split(
    mt: &Matcher<'_>,
    n: &Node,
    rank: usize,
    d: usize,
) -> Result<usize, ImportError> {
    let h = n.outputs.len();
    if h == 0 || !d.is_multiple_of(h) {
        return refuse("invalid attention head count".into());
    }
    let mut axis = None;
    for a in &n.attrs {
        match a.name.as_str() {
            "axis" => axis = a.i,
            "num_outputs" if a.i == Some(h as i64) && n.inputs.len() == 1 => {}
            _ => return Err(attr(n, &a.name, "unexpected head Split attribute")),
        }
    }
    if axis != Some(-1) && axis != Some((rank - 1) as i64) {
        return Err(attr(n, "axis", "head Split must split the feature axis"));
    }
    if let Some(name) = n.inputs.get(1).filter(|s| !s.is_empty()) {
        let t = mt.init(name)?;
        if t.dtype != INT64 || t.dims != [h as i64] || t.ints()? != vec![(d / h) as i64; h] {
            return refuse("expected equal head widths in Split".into());
        }
    }
    Ok(h)
}

pub(crate) fn parse_branch<'g>(
    mt: &mut Matcher<'g>,
    (layer, v_q, q): &(LinearLayer, &'g str, QParams),
    (rank, s): (usize, usize),
) -> Result<AttnBranch<'g>, ImportError> {
    let d = layer.n;
    let (v, kind) = if follows(mt, v_q, "DequantizeLinear") {
        let (f, qp) = to_float(mt, v_q, ValKind::Int8(Some(*q)))?;
        (f, ValKind::Float(Some(qp)))
    } else {
        (*v_q, ValKind::Int8(Some(*q)))
    };
    let mut key_transposed = false;
    let (layout, mut vals) = if follows(mt, v, "Split") {
        let split = read_op(mt, v, "Split")?;
        let h = check_head_split(mt, split, rank, d)?;
        (
            HeadLayout::Split(h),
            split.outputs.iter().map(|o| (o.as_str(), kind)).collect(),
        )
    } else if follows(mt, v, "Reshape") {
        let in_dims: &[usize] = if rank == 3 { &[1, s, d] } else { &[s, d] };
        let (shaped, dims) = reshape_tensor(mt, v, in_dims, rank + 1)?;
        let h = dims[rank - 1];
        if dims[..rank - 1] != in_dims[..rank - 1]
            || h == 0
            || !d.is_multiple_of(h)
            || dims[rank] != d / h
        {
            return refuse("expected token-major head Reshape".into());
        }
        let tr = read_op(mt, shaped, "Transpose")?;
        let (perm, kt): (&[i64], &[i64]) = if rank == 3 {
            (&[0, 2, 1, 3], &[0, 2, 3, 1])
        } else {
            (&[1, 0, 2], &[1, 2, 0])
        };
        key_transposed = permutation(tr, kt);
        if !key_transposed && !permutation(tr, perm) {
            return Err(attr(tr, "perm", "invalid head Transpose perm"));
        }
        (HeadLayout::Batched(h), vec![(output(tr)?, kind)])
    } else {
        (HeadLayout::Single, vec![(v, kind)])
    };

    let eff_rank = rank + usize::from(matches!(layout, HeadLayout::Batched(_)));
    let mut swap: Vec<i64> = (0..eff_rank as i64).collect();
    swap.swap(eff_rank - 1, eff_rank - 2);
    let mut role = None;
    for (val, vkind) in &mut vals {
        let mut is_key = key_transposed;
        if matches!(*vkind, ValKind::Int8(_)) && follows(mt, val, "DequantizeLinear") {
            let (f, qp) = to_float(mt, val, *vkind)?;
            *val = f;
            *vkind = ValKind::Float(Some(qp));
        }
        if !is_key && follows(mt, val, "Transpose") {
            let tr = read_op(mt, val, "Transpose")?;
            if !permutation(tr, &swap) {
                return Err(attr(tr, "perm", "expected key last-two-dim Transpose"));
            }
            *val = output(tr)?;
            is_key = true;
        }
        if matches!(*vkind, ValKind::Int8(_)) && follows(mt, val, "DequantizeLinear") {
            let (f, qp) = to_float(mt, val, *vkind)?;
            *val = f;
            *vkind = ValKind::Float(Some(qp));
        }
        let readers = mt.live(val);
        let [idx] = readers.as_slice() else {
            return refuse(format!(
                "expected single reader for attention branch {val:?}"
            ));
        };
        let mm = &mt.g.nodes[*idx];
        let cur_role = match mm.op.as_str() {
            "MatMul" => {
                if is_key {
                    if mm.inputs.get(1).map(String::as_str) != Some(*val) {
                        return refuse("transposed K must feed MatMul input 1".into());
                    }
                    1
                } else if mm.inputs.first().map(String::as_str) == Some(*val) {
                    0
                } else if mm.inputs.get(1).map(String::as_str) == Some(*val) {
                    2
                } else {
                    return refuse("branch does not feed MatMul".into());
                }
            }
            "QLinearMatMul" => {
                if is_key {
                    if mm.inputs.get(3).map(String::as_str) != Some(*val) {
                        return refuse("transposed K must feed QLinearMatMul input 3".into());
                    }
                    1
                } else if mm.inputs.first().map(String::as_str) == Some(*val) {
                    0
                } else if mm.inputs.get(3).map(String::as_str) == Some(*val) {
                    2
                } else {
                    return refuse("branch does not feed QLinearMatMul".into());
                }
            }
            _ => {
                return refuse(format!(
                    "expected MatMul or QLinearMatMul on attention branch, got {}",
                    label(mm)
                ));
            }
        };
        if role.replace(cur_role).is_some_and(|r| r != cur_role) {
            return refuse("inconsistent head roles across Split outputs".into());
        }
    }
    Ok(AttnBranch {
        layout,
        values: vals,
        role: role.ok_or_else(|| ImportError::Graph("no attention heads".into()))?,
    })
}

pub(crate) type FloatShift<'g> = (&'g str, f64, Option<(u8, bool)>);

pub(crate) fn parse_float_shift<'g>(
    mt: &mut Matcher<'g>,
    cur: &'g str,
    base_scale: f32,
) -> Result<FloatShift<'g>, ImportError> {
    let mut v = cur;
    let mut div_factor = 1.0f64;
    let mut saw_scale_op = false;
    let live = mt.live(v);
    if let &[idx] = live.as_slice() {
        let op = mt.g.nodes[idx].op.as_str();
        if op == "Div" {
            let n = mt.sole(v)?;
            check_no_attrs(n)?;
            if n.inputs[0] != v {
                return refuse(format!("{}: Div divisor must be input 1", label(n)));
            }
            div_factor = f64::from(scalar_factor(mt, &n.inputs[1])?);
            v = output(n)?;
            saw_scale_op = true;
        } else if op == "Mul" {
            let other_name = mt.g.nodes[idx]
                .inputs
                .iter()
                .find(|s| s.as_str() != v)
                .cloned()
                .unwrap_or_default();
            if let Ok(t) = mt.init(&other_name)
                && (t.dims.is_empty() || t.dims == [1])
            {
                let n = mt.sole(v)?;
                check_no_attrs(n)?;
                let m = f64::from(scalar_factor(mt, &other_name)?);
                div_factor = 1.0 / m;
                v = output(n)?;
                saw_scale_op = true;
            }
        }
    }
    if follows(mt, v, "Floor") {
        let fl = mt.sole(v)?;
        check_no_attrs(fl)?;
        let ratio = div_factor / f64::from(base_scale);
        let shift = exact_pow2_shift(ratio).ok_or_else(|| {
            ImportError::Graph(format!(
                "{}: Floor scale ratio {ratio} is not an exact power of two",
                label(fl)
            ))
        })?;
        return Ok((output(fl)?, 1.0, Some((shift, true))));
    }
    if saw_scale_op {
        return Ok((v, f64::from(base_scale) / div_factor, None));
    }
    Ok((v, f64::from(base_scale), None))
}
