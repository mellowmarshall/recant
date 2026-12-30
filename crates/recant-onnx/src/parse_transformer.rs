//! Follow each branch from its unique normalization edge to the opposite Add.

use crate::ImportError;
use crate::graph::QParams;
use crate::linear::check_no_attrs;
use crate::norm::{self, Norm};
use crate::parse_attention::ATTN_OPS;
use crate::parse_attention_qdq::{ValKind, check_all_used, enter_input, exit_output, require_int8};
use crate::parse_multi_head::{attention, linear, read};
use crate::parse_revnet::{check_concat, check_split};
use crate::proto::Model;
use crate::qparams::{Matcher, output, refuse};
use crate::rev_transformer::{Block, MAX_BLOCKS, RevTransformer};
use crate::wellformed::{check_nodes, check_opset, default_opset, value_shape};

fn norm_edge<'g>(
    mt: &mut Matcher<'g>,
    v: &'g str,
    qp: Option<QParams>,
    dims: (usize, usize, usize),
) -> Result<(Norm, &'g str), ImportError> {
    let mut matches = mt
        .live(v)
        .into_iter()
        .filter(|&i| !mt.used[i] && mt.g.nodes[i].op == "DequantizeLinear");
    let Some(i) = matches.next() else {
        return refuse(format!("no normalization edge from {v:?}"));
    };
    let dq = &mt.g.nodes[i];
    if matches.next().is_some() || dq.inputs[0] != v {
        return refuse("ambiguous normalization input".into());
    }
    mt.used[i] = true;
    norm::from_dq(mt, dq, qp, dims)
}

fn update<'g>(
    mt: &mut Matcher<'g>,
    dst: &str,
    delta: &str,
    got: QParams,
    stream: QParams,
) -> Result<&'g str, ImportError> {
    let add = mt.sole(delta)?;
    let pair = add.inputs.as_slice();
    if got != stream
        || got.zero != 0
        || add.op != "Add"
        || (pair != [dst, delta] && pair != [delta, dst])
    {
        return refuse("expected an isolated same-encoding residual Add".into());
    }
    check_no_attrs(add)?;
    output(add)
}

pub(crate) fn parse(m: &Model) -> Result<RevTransformer, ImportError> {
    check_opset(m)?;
    let g = &m.graph;
    let mut ops = ATTN_OPS.to_vec();
    ops.extend_from_slice(norm::OPS);
    check_nodes(g, &ops)?;
    let ([x], [y]) = (g.inputs.as_slice(), g.outputs.as_slice()) else {
        return refuse("expected one transformer input and output".into());
    };
    let (r, s, w, e) = value_shape(x, true, false)?;
    let (ro, so, wo, eo) = value_shape(y, true, false)?;
    if (r, s, w) != (ro, so, wo) {
        return refuse("transformer input and output shapes differ".into());
    }
    let mut mt = Matcher::new(g);
    let (v, kind) = enter_input(&mut mt, &x.name, e)?;
    let mut qp = require_int8(v, kind)?;
    let split = read(&mut mt, v, "Split")?;
    let [a, b] = split.outputs.as_slice() else {
        return refuse("expected two streams".into());
    };
    let (mut a, mut b) = (a.as_str(), b.as_str());
    let opset = default_opset(m);
    let d = check_split(&mt, split, opset, r, w)?;
    let dims = (r, s, d);
    let mut blocks = Vec::new();
    loop {
        if let Some(i) = mt
            .live(a)
            .into_iter()
            .find(|&i| mt.g.nodes[i].op == "Concat" && !mt.used[i])
        {
            let cat = &g.nodes[i];
            if cat.inputs.as_slice() != [a, b] {
                return refuse("invalid stream order".into());
            }
            check_concat(cat, r)?;
            mt.used[i] = true;
            exit_output(&mut mt, output(cat)?, ValKind::Int8(qp), &y.name, eo)?;
            break;
        }
        if blocks.len() >= MAX_BLOCKS {
            return Err(ImportError::TooMany {
                what: "transformer blocks",
                limit: MAX_BLOCKS,
            });
        }
        let (norm1, x2) = norm_edge(&mut mt, b, qp, dims)?;
        let stream = norm1.input;
        qp = Some(stream);
        let (attention, f, fq) = attention(&mut mt, x2, Some(norm1.output), dims)?;
        a = update(&mut mt, a, f, fq, stream)?;
        let (norm2, y1) = norm_edge(&mut mt, a, qp, dims)?;
        let (up, h, hq) = linear(&mut mt, y1, norm2.output, dims)?;
        if up.n > 512 {
            return refuse("feed-forward width exceeds 512".into());
        }
        let (down, delta, dq) = linear(&mut mt, h, hq, (r, s, up.n))?;
        if down.n != d {
            return refuse("feed-forward output width mismatch".into());
        }
        b = update(&mut mt, b, delta, dq, stream)?;
        blocks.push(Block {
            norm1,
            attention,
            norm2,
            ffn: [up, down],
        });
    }
    check_all_used(&mt)?;
    let stream = qp.ok_or_else(|| ImportError::Graph("missing stream params".into()))?;
    let net = RevTransformer {
        stream,
        tokens: s,
        width: d,
        blocks,
    };
    net.validate()?;
    Ok(net)
}
