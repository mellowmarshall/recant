//! Requantize QKV, evaluate each head with the model's integer softmax
//! table and project the concatenated contexts into the F increment.

use super::circuit::Island;
use super::kernels::winner;
use super::transformer::{projection, quantize};
use crate::attention::{ATTN_SCALE, ATTN_SHIFT, AttnConfig, MultiHeadAttention};
use std::fmt::Write;

fn softmax(island: &mut Island, cfg: &AttnConfig, scores: &[String]) {
    for v in ["maximum", "distance", "exponential", "denominator"] {
        island.scalar(v);
    }
    let mut lut = String::new();
    for (i, &value) in cfg.lut.table.iter().enumerate() {
        if value != 0 {
            let cmp = if i + 1 == cfg.lut.table.len() {
                ">="
            } else {
                "=="
            };
            let _ = writeln!(
                lut,
                "exponential += ((distance {cmp} {i}) as u32) * {value}"
            );
        }
    }
    island.function("lookup", &lut);
    let mut body = String::new();
    if scores.len() == 1 {
        body.push_str("maximum += score0\n");
    } else {
        for (i, score) in scores.iter().enumerate() {
            let _ = writeln!(body, "if {} {{ maximum += {score} }}", winner(scores, i));
        }
    }
    for (i, score) in scores.iter().enumerate() {
        let _ = writeln!(
            body,
            "with {{ distance += maximum - {score}; cant lookup() }} do {{ exp{i} += exponential }}\ndenominator += exp{i}"
        );
    }
    for i in 0..scores.len() {
        let _ = writeln!(body, "weight{i} += (exp{i} * {ATTN_SCALE}) / denominator");
    }
    island.function("softmax", &body);
}

fn context(island: &mut Island, block: &MultiHeadAttention, qkv: &[String], dst: &[String]) {
    let cfg = &block.attn;
    let (s, d) = (cfg.seq_len, block.wo.k);
    let scores = island.tensor("score", s);
    island.tensor("exp", s);
    island.tensor("weight", s);
    softmax(island, cfg, &scores);
    let mut body = String::new();
    let n = s * d;
    let (q, kv) = qkv.split_at(n);
    let (k, v) = kv.split_at(n);
    for head in 0..block.num_heads {
        let index = |token: usize, lane: usize| token * d + head * cfg.d_k + lane;
        for i in 0..s {
            let mut row = String::new();
            for (j, score) in scores.iter().enumerate() {
                row.push_str("with {\n");
                for lane in 0..cfg.d_k {
                    let _ = writeln!(
                        row,
                        "    acc += ({} - {}) * ({} - {})",
                        q[index(i, lane)],
                        cfg.zq as u32,
                        k[index(j, lane)],
                        cfg.zk as u32
                    );
                }
                let _ = writeln!(
                    row,
                    "}} do {{ {score} += (((acc * parameter) as i32) >>$ {}) as u32 }}",
                    cfg.scale.shift
                );
            }
            let name = format!("score_{head}_{i}");
            island.function(&name, &row);
            let _ = writeln!(body, "cant {name}()\ncant softmax()");
            for lane in 0..cfg.d_v {
                body.push_str("with {\n");
                for j in 0..s {
                    let _ = writeln!(
                        body,
                        "    acc += weight{j} * ({} - {})",
                        v[index(j, lane)],
                        cfg.zv as u32
                    );
                }
                let _ = writeln!(
                    body,
                    "}} do {{ {} += ((((acc + {}) as i32) >>$ {ATTN_SHIFT}) as u32) + {} }}",
                    dst[index(i, lane)],
                    ATTN_SCALE / 2,
                    cfg.zv as u32
                );
            }
            let _ = writeln!(body, "recant softmax()\nrecant {name}()");
        }
    }
    island.function("join_heads", &body);
}

pub(super) fn build(
    island: &mut Island,
    block: &MultiHeadAttention,
) -> Result<(Vec<String>, Vec<String>), String> {
    island.arithmetic();
    let n = block.wo.k * block.attn.seq_len;
    let raw = island.tensor("sum", 3 * n);
    let qkv = island.tensor("projected", 3 * n);
    let joined = island.tensor("context", n);
    let mut body = String::new();
    for (j, layer) in block.qkv.iter().enumerate() {
        let name = format!("quantize{j}");
        quantize(island, &name, layer)?;
        for i in j * n..(j + 1) * n {
            let _ = writeln!(
                body,
                "with {{ acc += {}; cant {name}() }} do {{ {} += q }}",
                raw[i], qkv[i]
            );
        }
    }
    context(island, block, &qkv, &joined);
    let delta = projection(island, "delta", &block.wo, &joined, false)?;
    body.push_str("cant join_heads()\ncant project_delta()");
    island.function("attend", &body);
    Ok((raw, delta))
}
