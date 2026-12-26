//! Head layout matching for batched and explicitly split attention.

use crate::ImportError;
use crate::attention::{AttnConfig, AttnSpec, MultiHeadAttention, ScaleSpec, softmax_lut};
use crate::graph::QParams;
use crate::linear::{check_no_attrs, match_qdq_linear, match_qlinear_matmul};
use crate::parse_attention::{Projection, projections, scaled_softmax};
use crate::parse_attention_qdq::{
    ValKind, check_all_used, enter_input, exit_output, require_int8, to_float,
};
use crate::proto::{Model, Node};
use crate::qparams::{Matcher, attr, label, output, refuse};
use crate::tensor::INT64;
use crate::wellformed::value_shape;

type Dims = (usize, usize, usize);

pub(crate) fn read<'g>(mt: &mut Matcher<'g>, v: &str, op: &str) -> Result<&'g Node, ImportError> {
    let n = mt.sole(v)?;
    if n.op != op || n.inputs[0] != v {
        return refuse(format!("expected {op} consuming {v:?} at input zero"));
    }
    Ok(n)
}

fn follows(mt: &Matcher<'_>, v: &str, op: &str) -> bool {
    matches!(mt.live(v).as_slice(), [i] if mt.g.nodes[*i].op == op)
}

fn permutation(n: &Node, want: &[i64]) -> bool {
    matches!(n.attrs.as_slice(), [a] if a.name == "perm" && a.ints == want
        && a.i.is_none() && a.f.is_none() && a.s.is_none() && !a.other)
}

fn reshape<'g>(
    mt: &mut Matcher<'g>,
    v: &str,
    input: &[usize],
    rank: usize,
) -> Result<(&'g str, Vec<usize>), ImportError> {
    let n = read(mt, v, "Reshape")?;
    if !n.attrs.is_empty()
        && !matches!(n.attrs.as_slice(),[a] if a.name=="allowzero" && a.i==Some(0) && !a.other && a.f.is_none() && a.s.is_none() && a.ints.is_empty())
    {
        return Err(attr(
            n,
            "allowzero",
            "expected the default reshape semantics",
        ));
    }
    let t = mt.init(&n.inputs[1])?;
    if t.dtype != INT64 || t.dims != [rank as i64] {
        return Err(ImportError::Shape {
            tensor: t.name.clone(),
            dims: t.dims.clone(),
        });
    }
    let mut dims = vec![];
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

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Batched(usize),
    Split(usize),
}

impl Layout {
    fn heads(self) -> usize {
        match self {
            Self::Batched(h) | Self::Split(h) => h,
        }
    }
}

struct Branch<'g> {
    layout: Layout,
    values: Vec<&'g str>,
    role: usize,
}

fn split_layout(mt: &Matcher<'_>, n: &Node, rank: usize, d: usize) -> Result<Layout, ImportError> {
    let h = n.outputs.len();
    if h == 0 || !d.is_multiple_of(h) {
        return refuse("invalid attention head count".into());
    }
    let mut axis = None;
    for a in &n.attrs {
        match a.name.as_str() {
            "axis" => axis = a.i,
            "num_outputs" if a.i == Some(h as i64) && n.inputs.len() == 1 => {}
            _ => return Err(attr(n, &a.name, "unexpected head split attribute")),
        }
    }
    if axis != Some(-1) && axis != Some((rank - 1) as i64) {
        return Err(attr(n, "axis", "heads must split the feature axis"));
    }
    if let Some(name) = n.inputs.get(1) {
        let t = mt.init(name)?;
        if t.dtype != INT64 || t.dims != [h as i64] || t.ints()? != vec![(d / h) as i64; h] {
            return refuse("expected equal head widths".into());
        }
    }
    Ok(Layout::Split(h))
}

fn branch<'g>(
    mt: &mut Matcher<'g>,
    (_, v, q): &Projection<'g>,
    (rank, s, d): Dims,
) -> Result<Branch<'g>, ImportError> {
    let dequant = |mt: &mut Matcher<'g>, val: &'g str| {
        to_float(mt, val, ValKind::Int8(Some(*q))).map(|p| p.0)
    };
    let float = follows(mt, v, "DequantizeLinear");
    let v = if float { dequant(mt, v)? } else { *v };
    let mut key = false;
    let (layout, mut values) = if follows(mt, v, "Split") {
        let split = read(mt, v, "Split")?;
        (
            split_layout(mt, split, rank, d)?,
            split.outputs.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    } else {
        let input = [1, s, d];
        let (shaped, dims) = reshape(mt, v, &input[3 - rank..], rank + 1)?;
        let h = dims[rank - 1];
        if dims[..rank - 1] != input[3 - rank..2] || !d.is_multiple_of(h) || dims[rank] != d / h {
            return refuse("expected token-major head reshape".into());
        }
        let tr = read(mt, shaped, "Transpose")?;
        let (perm, kt): (&[i64], &[i64]) = if rank == 3 {
            (&[0, 2, 1, 3], &[0, 2, 3, 1])
        } else {
            (&[1, 0, 2], &[1, 2, 0])
        };
        key = permutation(tr, kt);
        if !key && !permutation(tr, perm) {
            return Err(attr(tr, "perm", "invalid head permutation"));
        }
        (Layout::Batched(h), vec![output(tr)?])
    };
    let r = rank + usize::from(matches!(layout, Layout::Batched(_)));
    let mut swap: Vec<i64> = (0..r as i64).collect();
    swap.swap(r - 1, r - 2);
    let mut role = None;
    for val in &mut values {
        let mut is_key = key;
        let needs_dq = !float && !follows(mt, val, "DequantizeLinear");
        if !float && !needs_dq {
            *val = dequant(mt, val)?;
        }
        if !is_key && follows(mt, val, "Transpose") {
            let tr = read(mt, val, "Transpose")?;
            if !permutation(tr, &swap) {
                return Err(attr(tr, "perm", "expected key transpose"));
            }
            *val = output(tr)?;
            is_key = true;
        }
        if needs_dq {
            *val = dequant(mt, val)?;
        }
        let readers = mt.live(val);
        let [idx] = readers.as_slice() else {
            return refuse("expected one reader per projection".into());
        };
        let mm = &mt.g.nodes[*idx];
        if mm.op != "MatMul" {
            return refuse("expected head MatMul".into());
        }
        let cur = if is_key {
            1
        } else if mm.inputs[0] == *val {
            0
        } else {
            2
        };
        if role.replace(cur).is_some_and(|r| r != cur) {
            return refuse("inconsistent head roles".into());
        }
    }
    Ok(Branch {
        layout,
        values,
        role: role.ok_or_else(|| ImportError::Graph("no heads".into()))?,
    })
}

fn core<'g>(
    mt: &mut Matcher<'g>,
    [q, k, v]: [&str; 3],
    rank: usize,
) -> Result<(&'g str, f32), ImportError> {
    let mm = read(mt, q, "MatMul")?;
    check_no_attrs(mm)?;
    if mm.inputs[1] != k {
        return refuse("Q and K heads differ".into());
    }
    let (sm, factor) = scaled_softmax(mt, output(mm)?, rank, true)?;
    let av = read(mt, output(sm)?, "MatMul")?;
    check_no_attrs(av)?;
    if av.inputs[1] != v {
        return refuse("attention and V heads differ".into());
    }
    Ok((output(av)?, factor))
}

fn join<'g>(
    mt: &mut Matcher<'g>,
    layout: Layout,
    ctx: &[&'g str],
    (rank, s, d): Dims,
) -> Result<&'g str, ImportError> {
    match layout {
        Layout::Batched(h) => {
            let tr = read(mt, ctx[0], "Transpose")?;
            if !permutation(tr, if rank == 3 { &[0, 2, 1, 3] } else { &[1, 0, 2] }) {
                return Err(attr(tr, "perm", "expected inverse head transpose"));
            }
            let input = [1, s, h, d / h];
            let (v, shape) = reshape(mt, output(tr)?, &input[3 - rank..], rank)?;
            if shape != [1, s, d][3 - rank..] {
                return refuse("invalid joined shape".into());
            }
            Ok(v)
        }
        Layout::Split(_) => {
            let n = read(mt, ctx[0], "Concat")?;
            crate::parse_revnet::check_concat(n, rank)?;
            if n.inputs != ctx {
                return refuse("attention heads must join in order".into());
            }
            output(n)
        }
    }
}

pub(crate) fn linear<'g>(
    mt: &mut Matcher<'g>,
    v: &'g str,
    qp: QParams,
    (rank, s, d): Dims,
) -> Result<Projection<'g>, ImportError> {
    if follows(mt, v, "QLinearMatMul") {
        let n = read(mt, v, "QLinearMatMul")?;
        return match_qlinear_matmul(mt, n, qp, s, d);
    }
    let (f, _) = to_float(mt, v, ValKind::Int8(Some(qp)))?;
    let mm = mt.sole(f)?;
    if mm.inputs[0] != f {
        return refuse("expected activation at input zero".into());
    }
    match_qdq_linear(mt, mm, qp, rank, s, d)
}

pub(crate) fn attention<'g>(
    mt: &mut Matcher<'g>,
    src: &'g str,
    qp: Option<QParams>,
    dims: Dims,
) -> Result<(MultiHeadAttention, &'g str, QParams), ImportError> {
    let (rank, s, d) = dims;
    if d > 128 || s > crate::attention::MAX_ATTN_SEQ {
        return refuse("attention dimensions exceed limits".into());
    }
    let mut branches = Vec::new();
    for p in projections(mt, src, ValKind::Int8(qp), dims)? {
        if p.0.n != d {
            return refuse("attention projections must preserve width".into());
        }
        branches.push((branch(mt, &p, dims)?, p));
    }
    branches.sort_by_key(|b| b.0.role);
    let Ok([(q, (wq, _, qa)), (k, (wk, _, ka)), (v, (wv, _, va))]) = <[_; 3]>::try_from(branches)
    else {
        return refuse("expected three projections".into());
    };
    if [q.role, k.role, v.role] != [0, 1, 2] || q.layout != k.layout || k.layout != v.layout {
        return refuse("incompatible Q/K/V branches".into());
    }
    let h = q.layout.heads();
    let mut ctx = Vec::new();
    let mut scale = None;
    let r = rank + usize::from(matches!(q.layout, Layout::Batched(_)));
    for i in 0..q.values.len() {
        let (c, f) = core(mt, [q.values[i], k.values[i], v.values[i]], r)?;
        if scale.replace(f).is_some_and(|prev| prev != f) {
            return refuse("head scales differ".into());
        }
        ctx.push(c);
    }
    let quantize = |mt: &mut Matcher<'g>, value| {
        let quant = read(mt, value, "QuantizeLinear")?;
        if mt.qdq(quant)? != va {
            return refuse("context quantization must match V".into());
        }
        output(quant)
    };
    let quantized = follows(mt, ctx[0], "QuantizeLinear");
    if quantized {
        for c in &mut ctx {
            *c = quantize(mt, c)?;
        }
    }
    let joined = join(mt, q.layout, &ctx, dims)?;
    let joined = if quantized {
        joined
    } else {
        quantize(mt, joined)?
    };
    let (wo, out, oq) = linear(mt, joined, va, dims)?;
    let (scale, temp) = ScaleSpec::from_real(qa.scale * ka.scale * scale.unwrap_or_default())?;
    let attn = AttnConfig {
        seq_len: s,
        d_k: d / h,
        d_v: d / h,
        zq: qa.zero,
        zk: ka.zero,
        zv: va.zero,
        scale,
        lut: softmax_lut(temp),
    };
    let block = MultiHeadAttention {
        qkv: [wq, wk, wv],
        wo,
        num_heads: h,
        attn,
    };
    block.validate()?;
    Ok((block, out, oq))
}

pub(crate) fn parse(model: &Model) -> Result<AttnSpec, ImportError> {
    let g = &model.graph;
    let ([x], [out]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse("expected one input and output".into());
    };
    let (r, s, d, e) = value_shape(x, true, false)?;
    let (ro, so, do_, eo) = value_shape(out, true, false)?;
    if (r, s, d) != (ro, so, do_) {
        return refuse("attention shapes differ".into());
    }
    let mut mt = Matcher::new(g);
    let (v, kind) = enter_input(&mut mt, &x.name, e)?;
    let (block, y, q) = attention(&mut mt, v, require_int8(v, kind)?, (r, s, d))?;
    exit_output(&mut mt, y, ValKind::Int8(Some(q)), &out.name, eo)?;
    check_all_used(&mt)?;
    Ok(AttnSpec::MultiHead(Box::new(block)))
}
