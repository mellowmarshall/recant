#![doc = "Exact IEEE-754 power-of-two scale/shift validation and ONNX opset-aware Split schema checks."]

use crate::ImportError;
use crate::linear::check_no_attrs;
use crate::parse_attention_qdq::scalar_factor;
use crate::proto::{Graph, Node};
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::silicon_attn_heads::follows;
use crate::tensor::INT64;

pub(crate) fn is_exact_f32_pow2(s: f32) -> bool {
    s.is_normal()
        && s > 0.0
        && (s.to_bits() & 0x007f_ffff) == 0
        && (s * (crate::silicon_check::F32_EXACT_INT_MAX as f32)).is_normal()
}

pub(crate) fn exact_f32_mul(a: f32, b: f32) -> Option<f32> {
    if !is_exact_f32_pow2(a) || !is_exact_f32_pow2(b) {
        return None;
    }
    let p = a * b;
    is_exact_f32_pow2(p).then_some(p)
}

pub(crate) fn exact_f32_div(a: f32, b: f32) -> Option<f32> {
    if !is_exact_f32_pow2(a) || !is_exact_f32_pow2(b) {
        return None;
    }
    let q = a / b;
    is_exact_f32_pow2(q).then_some(q)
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

pub(crate) struct FloatShift<'g> {
    pub(crate) val: &'g str,
    pub(crate) eff_scale: f64,
    pub(crate) floored: Option<(u8, bool)>,
    pub(crate) exact_pow2: bool,
}

pub(crate) fn parse_float_shift<'g>(
    mt: &mut Matcher<'g>,
    cur: &'g str,
    base_scale: f32,
) -> Result<FloatShift<'g>, ImportError> {
    let mut v = cur;
    let mut div_factor = 1.0f64;
    let mut saw_scale_op = false;
    let mut exact_pow2 = is_exact_f32_pow2(base_scale);
    let live = mt.live(v);
    if let &[idx] = live.as_slice() {
        let op = mt.g.nodes[idx].op.as_str();
        if op == "Div" {
            let n = mt.sole(v)?;
            check_no_attrs(n)?;
            if n.inputs[0] != v {
                return refuse(format!("{}: Div divisor must be input 1", label(n)));
            }
            let d_f32 = scalar_factor(mt, &n.inputs[1])?;
            exact_pow2 = exact_pow2
                && exact_f32_div(base_scale, d_f32).is_some()
                && exact_f32_div(d_f32, base_scale).is_some();
            div_factor = f64::from(d_f32);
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
                let m_f32 = scalar_factor(mt, &other_name)?;
                exact_pow2 = exact_pow2
                    && exact_f32_mul(base_scale, m_f32)
                        .and_then(|p| exact_f32_div(1.0f32, p))
                        .is_some();
                div_factor = 1.0 / f64::from(m_f32);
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
        return Ok(FloatShift {
            val: output(fl)?,
            eff_scale: 1.0,
            floored: Some((shift, true)),
            exact_pow2,
        });
    }
    if saw_scale_op {
        return Ok(FloatShift {
            val: v,
            eff_scale: f64::from(base_scale) / div_factor,
            floored: None,
            exact_pow2,
        });
    }
    Ok(FloatShift {
        val: v,
        eff_scale: f64::from(base_scale),
        floored: None,
        exact_pow2,
    })
}

pub(crate) fn check_split_opset_attrs(n: &Node, opset: i64) -> Result<(), ImportError> {
    if n.inputs.len() > 2 {
        return Err(ImportError::Arity {
            node: label(n),
            inputs: n.inputs.len(),
            outputs: n.outputs.len(),
        });
    }
    let has_split_in = n.inputs.get(1).is_some_and(|s| !s.is_empty());
    let mut saw_axis = false;
    let mut saw_split_attr = false;
    let mut num_outputs = None;
    for a in &n.attrs {
        match a.name.as_str() {
            "axis" => {
                if saw_axis
                    || a.i.is_none()
                    || a.f.is_some()
                    || a.s.is_some()
                    || !a.ints.is_empty()
                    || a.other
                {
                    return Err(attr(n, "axis", "expected single integer axis"));
                }
                saw_axis = true;
            }
            "split" => {
                if opset >= 13 {
                    return Err(attr(
                        n,
                        "split",
                        "Split attribute 'split' is removed in ONNX opset >= 13; pass split as input 1",
                    ));
                }
                if saw_split_attr || a.i.is_some() || a.f.is_some() || a.s.is_some() || a.other {
                    return Err(attr(n, "split", "expected single ints split attribute"));
                }
                saw_split_attr = true;
            }
            "num_outputs" => {
                if opset < 18 {
                    return Err(attr(
                        n,
                        "num_outputs",
                        "Split attribute 'num_outputs' requires ONNX opset >= 18",
                    ));
                }
                if num_outputs.is_some()
                    || a.i.is_none()
                    || a.f.is_some()
                    || a.s.is_some()
                    || !a.ints.is_empty()
                    || a.other
                {
                    return Err(attr(
                        n,
                        "num_outputs",
                        "expected single integer num_outputs",
                    ));
                }
                num_outputs = a.i;
            }
            _ => return Err(attr(n, &a.name, "unsupported Split attribute")),
        }
    }
    if opset < 13 && has_split_in {
        return refuse(format!(
            "{}: Split 2nd input tensor requires ONNX opset >= 13, got opset {opset}",
            label(n)
        ));
    }
    if opset >= 18 {
        if has_split_in && num_outputs.is_some() {
            return refuse(format!(
                "{}: Split in ONNX opset {opset} cannot specify both input 'split' and attribute 'num_outputs'",
                label(n)
            ));
        }
        if !has_split_in && num_outputs.is_none() {
            return refuse(format!(
                "{}: Split in ONNX opset {opset} requires either input 'split' or attribute 'num_outputs'",
                label(n)
            ));
        }
    }
    if let Some(no) = num_outputs
        && no != n.outputs.len() as i64
    {
        return Err(attr(
            n,
            "num_outputs",
            "Split num_outputs must match node output count",
        ));
    }
    Ok(())
}

fn checked_split_sizes(
    n: &Node,
    raw: &[i64],
    out_n: usize,
    total_w: usize,
) -> Result<Vec<usize>, ImportError> {
    if raw.len() != out_n {
        return refuse(format!(
            "{}: Split size count {} != outputs {out_n}",
            label(n),
            raw.len()
        ));
    }
    let mut sizes = Vec::with_capacity(out_n);
    let mut sum = 0usize;
    for &v in raw {
        let sz = usize::try_from(v).ok().filter(|&x| x > 0).ok_or_else(|| {
            ImportError::Graph(format!("{}: Split sizes must be positive", label(n)))
        })?;
        sum = sum
            .checked_add(sz)
            .ok_or_else(|| ImportError::Graph(format!("{}: Split sizes overflow", label(n))))?;
        sizes.push(sz);
    }
    if sum != total_w {
        return refuse(format!(
            "{}: Split sizes sum to {sum}, expected {total_w}",
            label(n)
        ));
    }
    Ok(sizes)
}

pub(crate) fn check_split_schema(
    g: &Graph,
    n: &Node,
    opset: i64,
    rank: usize,
    total_w: usize,
    expected_outputs: Option<usize>,
) -> Result<Vec<usize>, ImportError> {
    check_split_opset_attrs(n, opset)?;
    let out_n = n.outputs.len();
    if out_n == 0 || expected_outputs.is_some_and(|want| out_n != want) {
        return refuse(format!(
            "{}: unexpected Split output count {out_n}",
            label(n)
        ));
    }
    let axis = n
        .attrs
        .iter()
        .find(|a| a.name == "axis")
        .and_then(|a| a.i)
        .unwrap_or(0);
    let norm = if axis < 0 { axis + rank as i64 } else { axis };
    if norm != (rank - 1) as i64 {
        return Err(attr(n, "axis", "Split must split the feature axis"));
    }
    if let Some(sp_name) = n.inputs.get(1).filter(|s| !s.is_empty()) {
        let t = g
            .initializers
            .iter()
            .find(|t| t.name == *sp_name)
            .ok_or_else(|| {
                ImportError::Graph(format!(
                    "{}: Split input {sp_name:?} is not a constant initializer",
                    label(n)
                ))
            })?;
        if t.dtype != INT64 || t.dims != [out_n as i64] {
            return Err(ImportError::Shape {
                tensor: t.name.clone(),
                dims: t.dims.clone(),
            });
        }
        return checked_split_sizes(n, &t.ints()?, out_n, total_w);
    }
    if let Some(sp_attr) = n.attrs.iter().find(|a| a.name == "split") {
        return checked_split_sizes(n, &sp_attr.ints, out_n, total_w);
    }
    if !total_w.is_multiple_of(out_n) {
        return refuse(format!(
            "{}: width {total_w} is not divisible by {out_n} equal splits",
            label(n)
        ));
    }
    Ok(vec![total_w / out_n; out_n])
}
